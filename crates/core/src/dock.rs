//! Coloured Dock and taskbar icons: each coloured profile's Claude shows Claude's icon in
//! the profile's colour. Off by default (`dock-icons`). Claude is never patched or re-signed.
//!
//! - **macOS:** the Dock takes the icon from the bundle a process runs from, so the profile
//!   runs from its own APFS clone of `Claude.app` (copy-on-write, shares disk blocks) with a
//!   Finder custom icon. That icon sits outside the code seal, so the signature stays valid
//!   and Keychain keeps the sign-in. The clone is refreshed when Claude updates.
//! - **Linux:** Claude starts with `--class=cpm-<slug>` and a matching `.desktop` launcher
//!   carries the coloured icon, so docks and app menus match the window to it.
//! - **Windows:** the desktop app gives the profile's windows their own taskbar group
//!   (AppUserModelID) and the coloured icon.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};
use crate::icon;
use crate::launch;
use crate::manager::Manager;
use crate::model::{color_hex, Profile, Target};
use crate::platform::{ClaudeInstall, InstallKind, LaunchCommand, Os, Platform, WindowTag};
use crate::process::Owner;

/// Per-profile folder (inside the profile's cpm folder) for icons and the macOS copy.
pub const DIR: &str = "dock";
const MARKER: &str = "dock.json";
const PNG: &str = "icon.png";
const ICO: &str = "icon.ico";
/// Chromium and Electron read the `.desktop` file name from this (Wayland app id).
pub const DESKTOP_ENV: &str = "CHROME_DESKTOP";

/// The X11 window class (and `.desktop` file stem) for a profile on Linux.
pub fn class_name(slug: &str) -> String {
    format!("cpm-{slug}")
}

/// The Windows AppUserModelID for a profile.
pub fn app_id(slug: &str) -> String {
    format!("cpm.{slug}")
}

/// What was last written, so icons and copies are only redone when something changed.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Marker {
    #[serde(default)]
    color: String,
    /// Claude's version when the macOS copy was made.
    #[serde(default)]
    source_version: Option<String>,
    /// The copy's own version when its icon was set (an update in the copy wipes the icon).
    #[serde(default)]
    app_version: Option<String>,
}

/// How to start a profile: from which install, with which extra arguments and environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockLaunch {
    pub install: ClaudeInstall,
    pub args: Vec<OsString>,
    pub env: Vec<(String, OsString)>,
}

impl DockLaunch {
    pub fn plain(install: &ClaudeInstall) -> Self {
        Self {
            install: install.clone(),
            args: Vec::new(),
            env: Vec::new(),
        }
    }
}

impl<P: Platform> Manager<P> {
    fn dock_dir(&self, slug: &str) -> PathBuf {
        self.profile_home(slug).join(DIR)
    }

    /// The profile and its colour, when coloured icons apply to it.
    fn dock_profile(&self, p: &Profile) -> Result<Option<&'static str>> {
        if !self.config()?.dock_icons() {
            return Ok(None);
        }
        Ok(p.color.as_deref().and_then(color_hex))
    }

    /// Which profile's copy of Claude an executable belongs to (macOS).
    pub(crate) fn app_of(&self, exe: &Path) -> Option<String> {
        // Cheap test first: this runs for every process on the system.
        if exe.file_name()? != "Claude" || !exe.to_string_lossy().contains(DIR) {
            return None;
        }
        let root = crate::paths::normalize(&self.store.dir().join("profiles"));
        let exe = crate::paths::normalize(exe);
        let parts: Vec<String> = exe
            .strip_prefix(&root)
            .ok()?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        match parts.as_slice() {
            // `normalize` lowercases on Windows, so compare without case.
            [slug, dir, app, c, m, file]
                if dir.eq_ignore_ascii_case(DIR)
                    && app.to_ascii_lowercase().ends_with(".app")
                    && c.eq_ignore_ascii_case("Contents")
                    && m.eq_ignore_ascii_case("MacOS")
                    && file.eq_ignore_ascii_case("Claude") =>
            {
                Some(slug.clone())
            }
            _ => None,
        }
    }

    /// Prepares a profile's coloured icon before it starts. `running` profiles are only
    /// brought forward, so their copy is left alone.
    pub(crate) fn dock_launch(
        &self,
        target: &Target,
        install: &ClaudeInstall,
        running: bool,
    ) -> Result<DockLaunch> {
        let plain = DockLaunch::plain(install);
        let Target::Profile(p) = target else {
            return Ok(plain);
        };
        let Some(hex) = self.dock_profile(p)? else {
            return Ok(plain);
        };
        let failed = |e: Error| Error::Dock(e.to_string());
        match self.platform.os() {
            Os::Macos if install.kind == InstallKind::MacBundle => {
                let app = self.ensure_app(p, hex, install, running).map_err(failed)?;
                Ok(DockLaunch {
                    install: ClaudeInstall {
                        kind: InstallKind::MacBundle,
                        path: app,
                    },
                    ..plain
                })
            }
            Os::Linux => {
                let class = class_name(&p.slug);
                self.write_launcher(p, hex, install).map_err(failed)?;
                Ok(DockLaunch {
                    args: vec![format!("--class={class}").into()],
                    env: vec![(DESKTOP_ENV.into(), format!("{class}.desktop").into())],
                    ..plain
                })
            }
            Os::Windows => {
                self.ensure_icons(p, hex, install).map_err(failed)?;
                Ok(plain)
            }
            _ => Ok(plain),
        }
    }

    /// Writes `icon.png` (and `icon.ico` on Windows) in the profile colour if missing or
    /// stale. Returns the dock folder.
    fn ensure_icons(&self, p: &Profile, hex: &str, install: &ClaudeInstall) -> Result<PathBuf> {
        let dir = self.dock_dir(&p.slug);
        let mut marker = read_marker(&dir);
        let windows = self.platform.os() == Os::Windows;
        let missing = !dir.join(PNG).exists() || (windows && !dir.join(ICO).exists());
        if marker.color != hex || missing {
            self.write_icons(&dir, hex, install)?;
            marker.color = hex.to_string();
            write_marker(&dir, &marker)?;
        }
        Ok(dir)
    }

    fn write_icons(&self, dir: &Path, hex: &str, install: &ClaudeInstall) -> Result<()> {
        fs::create_dir_all(dir).at(dir)?;
        let img = icon::profile_icon(icon_source(install).as_deref(), hex);
        let png = dir.join(PNG);
        fs::write(&png, icon::encode_png(&img)).at(&png)?;
        if self.platform.os() == Os::Windows {
            let sizes: Vec<icon::Rgba> = [256, 48, 32, 16]
                .iter()
                .map(|&s| icon::resize(&img, s))
                .collect();
            let ico = dir.join(ICO);
            fs::write(&ico, icon::encode_ico(&sizes)).at(&ico)?;
        }
        Ok(())
    }

    /// macOS: the profile's copy of Claude with its coloured icon, made or refreshed as
    /// needed. Returns the bundle to launch.
    fn ensure_app(
        &self,
        p: &Profile,
        hex: &str,
        install: &ClaudeInstall,
        running: bool,
    ) -> Result<PathBuf> {
        let dir = self.dock_dir(&p.slug);
        let want = dir.join(app_name(p));
        let existing = find_app(&dir);
        if running {
            return Ok(existing.unwrap_or_else(|| install.path.clone()));
        }
        let app = match existing {
            Some(e) if e != want => {
                fs::rename(&e, &want).at(&want)?;
                want
            }
            _ => want,
        };
        let mut marker = read_marker(&dir);
        let source_version = bundle_version(&install.path);
        // Copy again when Claude itself updated, unless the copy already updated itself to
        // the same version. Never copy over a copy that is newer than Claude.
        let stale = !app.exists()
            || (source_version != marker.source_version && source_version != bundle_version(&app));
        if stale {
            self.platform.clone_app(&install.path, &app)?;
            marker.source_version = source_version;
        }
        let app_version = bundle_version(&app);
        if stale || marker.color != hex || marker.app_version != app_version {
            self.write_icons(&dir, hex, install)?;
            self.platform.set_file_icon(&app, &dir.join(PNG))?;
            marker.color = hex.to_string();
            marker.app_version = app_version;
        }
        write_marker(&dir, &marker)?;
        Ok(app)
    }

    /// Linux: `~/.local/share/applications/cpm-<slug>.desktop`, which starts the profile and
    /// gives its windows the coloured icon.
    fn write_launcher(&self, p: &Profile, hex: &str, install: &ClaudeInstall) -> Result<()> {
        let Some(apps) = self.platform.launcher_dir() else {
            return Ok(());
        };
        let dir = self.ensure_icons(p, hex, install)?;
        let target = Target::Profile(p.clone());
        let class = class_name(&p.slug);
        let mut cmd = launch::build(
            install,
            Some(&self.data_dir(&target)),
            self.code_dir(&target).as_deref(),
        );
        cmd.args.push(format!("--class={class}").into());
        cmd.env
            .push((DESKTOP_ENV.into(), format!("{class}.desktop").into()));
        let entry = desktop_entry(&p.name, &class, &cmd, &dir.join(PNG));
        let file = apps.join(format!("{class}.desktop"));
        if fs::read_to_string(&file).ok().as_deref() != Some(entry.as_str()) {
            fs::create_dir_all(&apps).at(&apps)?;
            fs::write(&file, entry).at(&file)?;
        }
        Ok(())
    }

    /// Brings launchers and copies in line with the profiles and the setting: Linux
    /// launchers are written or removed, unused macOS copies are deleted. Best effort.
    pub fn refresh_dock(&self) -> Result<()> {
        let reg = self.registry()?;
        let instances = self.instances_with(&reg);
        let install = self.install();
        let launchers = self.platform.launcher_dir();
        for p in &reg.profiles {
            let hex = self.dock_profile(p)?;
            let running = instances.iter().any(|i| {
                i.owner == Owner::Profile(p.slug.clone()) || i.app.as_ref() == Some(&p.slug)
            });
            match (hex, &install) {
                (Some(hex), Some(install)) if self.platform.os() == Os::Linux => {
                    self.write_launcher(p, hex, install)?;
                }
                (Some(_), _) => {}
                (None, _) => {
                    if let Some(apps) = &launchers {
                        let _ =
                            fs::remove_file(apps.join(format!("{}.desktop", class_name(&p.slug))));
                    }
                    let dir = self.dock_dir(&p.slug);
                    if !running && dir.exists() {
                        fs::remove_dir_all(&dir).at(&dir)?;
                    }
                }
            }
        }
        // Launchers of deleted profiles.
        if let Some(apps) = &launchers {
            for entry in fs::read_dir(apps).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(slug) = name
                    .strip_prefix("cpm-")
                    .and_then(|n| n.strip_suffix(".desktop"))
                else {
                    continue;
                };
                if !reg.profiles.iter().any(|p| p.slug == slug) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Ok(())
    }

    /// Windows: what each running coloured profile's windows should be tagged with.
    pub fn window_tags(&self) -> Result<Vec<(u32, WindowTag)>> {
        if self.platform.os() != Os::Windows || !self.config()?.dock_icons() {
            return Ok(Vec::new());
        }
        let Some(install) = self.install() else {
            return Ok(Vec::new());
        };
        let reg = self.registry()?;
        let mut out = Vec::new();
        for i in self.instances_with(&reg) {
            let Owner::Profile(slug) = &i.owner else {
                continue;
            };
            let Some(p) = reg.profiles.iter().find(|p| &p.slug == slug) else {
                continue;
            };
            let Some(hex) = self.dock_profile(p)? else {
                continue;
            };
            let dir = self.ensure_icons(p, hex, &install)?;
            out.push((
                i.pid,
                WindowTag {
                    app_id: app_id(slug),
                    icon: dir.join(ICO),
                    name: format!("Claude ({})", p.name),
                },
            ));
        }
        Ok(out)
    }

    /// Windows: tags running profiles' windows. Cheap to call often (the desktop app polls).
    pub fn tag_windows(&self) -> Result<()> {
        for (pid, tag) in self.window_tags()? {
            self.platform.tag_windows(pid, &tag)?;
        }
        Ok(())
    }
}

/// The bundle's file name, which the Dock shows under the icon.
fn app_name(p: &Profile) -> String {
    let clean: String = p
        .name
        .chars()
        .map(|c| if matches!(c, '/' | ':') { '-' } else { c })
        .collect();
    format!("Claude {}.app", clean.trim())
}

fn find_app(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension().is_some_and(|e| e == "app")
                && !p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
}

fn read_marker(dir: &Path) -> Marker {
    fs::read(dir.join(MARKER))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_marker(dir: &Path, m: &Marker) -> Result<()> {
    fs::create_dir_all(dir).at(dir)?;
    let path = dir.join(MARKER);
    let json = serde_json::to_vec_pretty(m).expect("marker serializes");
    fs::write(&path, json).at(&path)
}

/// `CFBundleVersion` from an app's XML `Info.plist`.
fn bundle_version(app: &Path) -> Option<String> {
    let xml = fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    plist_string(&xml, "CFBundleVersion")
}

fn plist_string(xml: &str, key: &str) -> Option<String> {
    let after = xml.split_once(&format!("<key>{key}</key>"))?.1;
    let value = after.trim_start().strip_prefix("<string>")?;
    Some(value.split_once("</string>")?.0.trim().to_string())
}

/// Claude's own icon file for an install, if one can be found.
fn icon_source(install: &ClaudeInstall) -> Option<PathBuf> {
    let candidates: Vec<PathBuf> = match install.kind {
        InstallKind::MacBundle => {
            let res = install.path.join("Contents/Resources");
            let mut c = vec![res.join("electron.icns")];
            c.extend(
                fs::read_dir(&res)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|e| e == "icns")),
            );
            c
        }
        // Squirrel keeps the app icon next to the launcher.
        InstallKind::WindowsSquirrel => install
            .path
            .parent()
            .map(|d| d.join("app.ico"))
            .into_iter()
            .collect(),
        InstallKind::Linux => ["512x512", "256x256"]
            .iter()
            .map(|s| {
                PathBuf::from(format!(
                    "/usr/share/icons/hicolor/{s}/apps/claude-desktop.png"
                ))
            })
            .chain([PathBuf::from("/usr/share/pixmaps/claude-desktop.png")])
            .collect(),
        _ => Vec::new(),
    };
    candidates.into_iter().find(|p| p.is_file())
}

/// A freedesktop.org `.desktop` entry that runs `cmd` (with its environment through `env`).
pub fn desktop_entry(name: &str, class: &str, cmd: &LaunchCommand, icon: &Path) -> String {
    let mut exec: Vec<String> = Vec::new();
    if !cmd.env.is_empty() {
        exec.push("env".into());
        for (k, v) in &cmd.env {
            exec.push(desktop_quote(&format!("{k}={}", v.to_string_lossy())));
        }
    }
    exec.push(desktop_quote(&cmd.program.to_string_lossy()));
    exec.extend(cmd.args.iter().map(|a| desktop_quote(&a.to_string_lossy())));
    let one_line = |s: &str| s.replace(['\n', '\r'], " ");
    format!(
        "[Desktop Entry]\nType=Application\nName=Claude ({})\nComment=Claude Desktop with the {} profile\n\
         Exec={}\nIcon={}\nStartupWMClass={class}\nTerminal=false\nCategories=Office;Utility;\n",
        one_line(name),
        one_line(name),
        exec.join(" "),
        one_line(&icon.to_string_lossy()),
    )
}

/// Quotes one `Exec` argument. Inside quotes `"`, `` ` ``, `$` and `\` are escaped with a
/// backslash, and that backslash is itself escaped for the file's string syntax. `%` is a
/// field code anywhere, so it's doubled.
fn desktop_quote(arg: &str) -> String {
    let arg = arg.replace('%', "%%");
    let plain = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:+,@%".contains(c));
    if plain {
        return arg;
    }
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_bundle_version() {
        let xml = "<dict>\n\t<key>CFBundleName</key>\n\t<string>Claude</string>\n\t<key>CFBundleVersion</key>\n\t<string>7.37095.0</string>\n</dict>";
        assert_eq!(
            plist_string(xml, "CFBundleVersion").as_deref(),
            Some("7.37095.0")
        );
        assert_eq!(plist_string(xml, "Missing"), None);
    }

    #[test]
    fn desktop_entry_quotes_exec_arguments() {
        let cmd = LaunchCommand {
            program: "/usr/bin/claude-desktop".into(),
            args: vec![
                "--user-data-dir=/home/me/.config/Claude-work".into(),
                "--class=cpm-work".into(),
            ],
            env: vec![("CLAUDE_CONFIG_DIR".into(), "/home/me/My $dir/100%".into())],
            wait: false,
        };
        let e = desktop_entry("Work", "cpm-work", &cmd, Path::new("/i/icon.png"));
        assert!(e.contains(
            "Exec=env \"CLAUDE_CONFIG_DIR=/home/me/My \\\\$dir/100%%\" /usr/bin/claude-desktop \
             --user-data-dir=/home/me/.config/Claude-work --class=cpm-work\n"
        ), "{e}");
        assert!(e.contains("StartupWMClass=cpm-work\n"));
        assert!(e.contains("Name=Claude (Work)\n"));
        assert!(e.contains("Icon=/i/icon.png\n"));
    }

    #[test]
    fn app_names_are_safe_file_names() {
        let p = Profile {
            slug: "w".into(),
            name: "Work/Team: A".into(),
            color: None,
            note: None,
            created_at: chrono::Utc::now(),
            signed_in_at: None,
        };
        assert_eq!(app_name(&p), "Claude Work-Team- A.app");
    }
}
