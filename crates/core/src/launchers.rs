//! Per-profile launchers: a "Claude (Work)" entry where the OS lists apps, so a profile opens
//! straight from Spotlight, the Start menu or the app menu. Off by default (`launchers`).
//!
//! A launcher runs this program as `<program> launch <slug>`, the same launch as everywhere
//! else, so the profile's folder, coloured icon and "bring it forward if open" all apply.
//! Claude itself is never copied or changed for this.
//!
//! - **macOS:** a tiny app (`Info.plist`, a shell script, an icon) in
//!   `~/Applications/Claude Profile Manager/`. It has no Dock icon of its own.
//! - **Windows:** a shortcut in the Start menu's `Claude Profile Manager` folder.
//! - **Linux:** `~/.local/share/applications/cpm-<slug>.desktop`, the same file coloured
//!   Dock icons use, so the app menu and the dock agree on one entry per profile.
//!
//! What was written is recorded in `launchers.json`, and only those files are ever replaced
//! or removed. Another tool's launchers with similar names are left alone, and so are the
//! launchers of another cpm data folder (a test setup with `CPM_HOME`, for example).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::dock::{class_name, desktop_entry, icon_source, DESKTOP_ENV};
use crate::error::{IoContext, Result};
use crate::icon;
use crate::launch;
use crate::manager::Manager;
use crate::model::{color_hex, Config, Profile, Target};
use crate::platform::{LaunchCommand, Os, Platform};

/// The folder for launchers in `~/Applications` (macOS) and the Start menu (Windows).
pub const FOLDER: &str = "Claude Profile Manager";
/// The subcommand launchers run, understood by both the CLI and the desktop app.
pub const LAUNCH_ARG: &str = "launch";
/// Bundle identifiers of macOS launchers start with this, followed by the profile id.
pub const BUNDLE_PREFIX: &str = "io.github.escalopa.claude-profile-manager.launcher.";
const INDEX: &str = "launchers.json";
/// Per-profile folder (inside the profile's cpm folder) for launcher icons.
const ICON_DIR: &str = "launcher";

/// `launchers.json`: the launcher written for each profile.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    entries: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    /// Everything the launcher was made from. A different stamp means write it again.
    stamp: String,
}

/// A profile's launcher as it should be. The icon is only made when it is written, since
/// recolouring takes a moment.
struct Plan {
    entry: Entry,
    write: Write,
}

enum Write {
    /// A macOS app bundle.
    Bundle {
        plist: String,
        script: String,
        hex: Option<&'static str>,
    },
    /// A Windows shortcut.
    Shortcut {
        target: PathBuf,
        args: String,
        hex: Option<&'static str>,
    },
    /// A Linux `.desktop` file, with its icon made beforehand when it is a launcher icon.
    Desktop {
        text: String,
        icon: Option<(PathBuf, Option<&'static str>)>,
    },
}

/// A launcher that exists, for showing where they went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LauncherInfo {
    pub slug: String,
    pub path: PathBuf,
}

impl<P: Platform> Manager<P> {
    /// Brings Dock icons and launchers in line with the profiles and settings. Best effort:
    /// a failure here never fails the change that triggered it.
    pub(crate) fn refresh_os(&self) {
        let _ = self.refresh_dock();
        let _ = self.refresh_launchers();
    }

    /// The launchers that exist now.
    pub fn launchers(&self) -> Result<Vec<LauncherInfo>> {
        let index: Index = self.store.read(INDEX)?;
        Ok(index
            .entries
            .into_iter()
            .filter(|(_, e)| e.path.exists())
            .map(|(slug, e)| LauncherInfo { slug, path: e.path })
            .collect())
    }

    /// Writes, updates or removes each profile's launcher to match the profiles and the
    /// `launchers` setting (and on Linux, `dock-icons`).
    pub fn refresh_launchers(&self) -> Result<()> {
        let cfg = self.config()?;
        let reg = self.registry()?;
        let _lock = self.store.lock()?;
        let mut index: Index = self.store.read(INDEX)?;
        let mut first_error = None;
        let mut entries = BTreeMap::new();
        for p in &reg.profiles {
            let old = index.entries.remove(&p.slug);
            let plan = self.plan(p, &cfg);
            let unchanged = matches!((&old, &plan), (Some(o), Some(n))
                if *o == n.entry && o.path.exists());
            if unchanged {
                entries.insert(p.slug.clone(), old.expect("checked above"));
                continue;
            }
            // Remove first: on a case-insensitive disk a renamed launcher can be the same file.
            if let Some(o) = &old {
                remove(&o.path);
            }
            if let Some(plan) = plan {
                match self.write(p, &plan) {
                    Ok(()) => {
                        entries.insert(p.slug.clone(), plan.entry);
                    }
                    Err(e) => {
                        first_error.get_or_insert(e);
                    }
                }
            }
        }
        // Profiles that were deleted.
        for old in index.entries.values() {
            remove(&old.path);
        }
        if self.platform.os() == Os::Linux {
            self.remove_stray_desktop_files(&entries);
        }
        if let Some(dir) = self.launcher_folder() {
            // Only removes it when empty.
            let _ = fs::remove_dir(dir);
        }
        self.store.write(INDEX, &Index { entries })?;
        first_error.map_or(Ok(()), Err)
    }

    /// `~/Applications/Claude Profile Manager` or the Start menu folder of the same name.
    fn launcher_folder(&self) -> Option<PathBuf> {
        match self.platform.os() {
            Os::Macos | Os::Windows => self.platform.launcher_dir().map(|d| d.join(FOLDER)),
            Os::Linux => None,
        }
    }

    fn plan(&self, p: &Profile, cfg: &Config) -> Option<Plan> {
        let launchers = cfg.launchers();
        let exe = self.platform.self_exe().filter(|_| launchers);
        let hex = p.color.as_deref().and_then(color_hex);
        let name = display_name(p);
        match self.platform.os() {
            Os::Macos => {
                let exe = exe?;
                let path = self
                    .launcher_folder()?
                    .join(format!("{}.app", file_name(&name)));
                let plist = info_plist(&name, &p.slug, hex);
                let script = launch_script(&exe, &p.slug, &name);
                let stamp = format!("{plist}{script}");
                Some(Plan {
                    entry: Entry { path, stamp },
                    write: Write::Bundle { plist, script, hex },
                })
            }
            Os::Windows => {
                let exe = exe?;
                let path = self
                    .launcher_folder()?
                    .join(format!("{}.lnk", file_name(&name)));
                let args = format!("{LAUNCH_ARG} {}", p.slug);
                let stamp = format!(
                    "{}|{args}|{}|{}",
                    exe.display(),
                    hex.unwrap_or_default(),
                    self.launcher_icon_dir(&p.slug).display()
                );
                Some(Plan {
                    entry: Entry { path, stamp },
                    write: Write::Shortcut {
                        target: exe,
                        args,
                        hex,
                    },
                })
            }
            Os::Linux => self.plan_desktop(p, cfg, exe, hex),
        }
    }

    /// Linux: one `.desktop` file per profile for both features. It runs the launcher when
    /// launchers are on, otherwise Claude directly. With coloured Dock icons it carries the
    /// window class and the Dock icon, so the dock matches windows to it.
    fn plan_desktop(
        &self,
        p: &Profile,
        cfg: &Config,
        exe: Option<PathBuf>,
        hex: Option<&'static str>,
    ) -> Option<Plan> {
        let dock_hex = hex.filter(|_| cfg.dock_icons());
        if exe.is_none() && dock_hex.is_none() {
            return None;
        }
        let apps = self.platform.launcher_dir()?;
        let class = dock_hex.map(|_| class_name(&p.slug));
        let cmd = match exe {
            Some(exe) => LaunchCommand {
                program: exe,
                args: vec![LAUNCH_ARG.into(), p.slug.clone().into()],
                env: Vec::new(),
                wait: false,
            },
            None => {
                let install = self.install()?;
                let target = Target::Profile(p.clone());
                let class = class.as_deref().expect("dock icons are on");
                let mut cmd = launch::build(
                    &install,
                    Some(&self.data_dir(&target)),
                    self.code_dir(&target).as_deref(),
                );
                cmd.args.push(format!("--class={class}").into());
                cmd.env
                    .push((DESKTOP_ENV.into(), format!("{class}.desktop").into()));
                cmd
            }
        };
        let (icon_path, icon) = match dock_hex {
            Some(_) => (self.dock_icon_png(&p.slug), None),
            None => {
                let png = self.launcher_icon_dir(&p.slug).join("icon.png");
                (png.clone(), Some((png, hex)))
            }
        };
        let text = desktop_entry(&p.name, class.as_deref(), &cmd, &icon_path);
        let path = apps.join(format!("{}.desktop", class_name(&p.slug)));
        let stamp = format!("{text}{}", hex.unwrap_or_default());
        Some(Plan {
            entry: Entry { path, stamp },
            write: Write::Desktop { text, icon },
        })
    }

    fn launcher_icon_dir(&self, slug: &str) -> PathBuf {
        self.profile_home(slug).join(ICON_DIR)
    }

    fn icon_image(&self, hex: Option<&str>) -> icon::Rgba {
        let source = self.install().as_ref().and_then(icon_source);
        icon::launcher_icon(source.as_deref(), hex)
    }

    fn write(&self, p: &Profile, plan: &Plan) -> Result<()> {
        let path = &plan.entry.path;
        let parent = path.parent().expect("launchers live in a folder");
        fs::create_dir_all(parent).at(parent)?;
        match &plan.write {
            Write::Bundle { plist, script, hex } => {
                let icns = icon::encode_icns(&self.icon_image(*hex));
                write_bundle(path, plist, script, &icns)
            }
            Write::Shortcut { target, args, hex } => {
                let dir = self.launcher_icon_dir(&p.slug);
                fs::create_dir_all(&dir).at(&dir)?;
                let img = self.icon_image(*hex);
                let sizes: Vec<icon::Rgba> = [256, 48, 32, 16]
                    .iter()
                    .map(|&s| icon::resize(&img, s))
                    .collect();
                let ico = dir.join("icon.ico");
                fs::write(&ico, icon::encode_ico(&sizes)).at(&ico)?;
                self.platform.create_shortcut(path, target, args, &ico)
            }
            Write::Desktop { text, icon } => {
                if let Some((png, hex)) = icon {
                    let dir = png.parent().expect("icons live in a folder");
                    fs::create_dir_all(dir).at(dir)?;
                    fs::write(png, icon::encode_png(&self.icon_image(*hex))).at(png)?;
                } else {
                    // The Dock icon, made by the Dock icon code when missing.
                    self.ensure_dock_icon(p)?;
                }
                fs::write(path, text).at(path)
            }
        }
    }

    /// Linux: `cpm-<slug>.desktop` files nobody wants any more, including ones written
    /// before `launchers.json` existed.
    fn remove_stray_desktop_files(&self, keep: &BTreeMap<String, Entry>) {
        let Some(apps) = self.platform.launcher_dir() else {
            return;
        };
        for entry in fs::read_dir(&apps).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(slug) = name
                .strip_prefix("cpm-")
                .and_then(|n| n.strip_suffix(".desktop"))
            else {
                continue;
            };
            if !keep.contains_key(slug) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// "Claude (Work)": how launchers, taskbar groups and app menus name a profile.
pub fn display_name(p: &Profile) -> String {
    format!("Claude ({})", p.name.replace(['\n', '\r'], " ").trim())
}

/// A name safe as a file name on every OS.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    clean.trim().trim_end_matches('.').to_string()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn info_plist(name: &str, slug: &str, hex: Option<&str>) -> String {
    let name = xml_escape(name);
    let version = env!("CARGO_PKG_VERSION");
    let colour = hex.unwrap_or("none");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>{name}</string>
	<key>CFBundleExecutable</key>
	<string>launch</string>
	<key>CFBundleIconFile</key>
	<string>icon</string>
	<key>CFBundleIdentifier</key>
	<string>{BUNDLE_PREFIX}{slug}</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>{name}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>{version}</string>
	<key>CFBundleVersion</key>
	<string>{version}</string>
	<key>LSUIElement</key>
	<true/>
	<key>CPMColour</key>
	<string>{colour}</string>
</dict>
</plist>
"#
    )
}

/// Single-quotes a value for `sh`.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

fn launch_script(exe: &Path, slug: &str, name: &str) -> String {
    format!(
        "#!/bin/sh\n# Made by Claude Profile Manager: opens {name}.\nexec {} {LAUNCH_ARG} {}\n",
        sh_quote(&exe.to_string_lossy()),
        sh_quote(slug),
    )
}

/// Builds the bundle next to `app` and swaps it in, so a failure never leaves half an app.
fn write_bundle(app: &Path, plist: &str, script: &str, icns: &[u8]) -> Result<()> {
    let parent = app.parent().expect("bundles live in a folder");
    let tmp = parent.join(".writing.app");
    if tmp.exists() {
        fs::remove_dir_all(&tmp).at(&tmp)?;
    }
    let contents = tmp.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos).at(&macos)?;
    fs::create_dir_all(&resources).at(&resources)?;
    let plist_path = contents.join("Info.plist");
    fs::write(&plist_path, plist).at(&plist_path)?;
    let exe = macos.join("launch");
    fs::write(&exe, script).at(&exe)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).at(&exe)?;
    }
    let icon_path = resources.join("icon.icns");
    fs::write(&icon_path, icns).at(&icon_path)?;
    if app.exists() {
        fs::remove_dir_all(app).at(app)?;
    }
    fs::rename(&tmp, app).at(app)
}

/// Removes a launcher this tool wrote. A macOS bundle is only removed when it is still one
/// of ours, in case something else was put in its place since.
fn remove(path: &Path) {
    if path.extension().is_some_and(|e| e == "app") {
        let ours = fs::read_to_string(path.join("Contents/Info.plist"))
            .is_ok_and(|p| p.contains(BUNDLE_PREFIX));
        if ours {
            let _ = fs::remove_dir_all(path);
        }
    } else {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe_everywhere() {
        assert_eq!(
            file_name("Claude (Work/Team: A?)"),
            "Claude (Work-Team- A-)"
        );
        assert_eq!(file_name("Claude (x)..."), "Claude (x)");
    }

    #[test]
    fn the_script_quotes_paths() {
        let s = launch_script(Path::new("/Apps/It's Here/cpm"), "work", "Claude (Work)");
        assert!(
            s.ends_with("exec '/Apps/It'\\''s Here/cpm' launch 'work'\n"),
            "{s}"
        );
    }

    #[test]
    fn the_plist_escapes_the_name() {
        let p = info_plist("Claude (A & <B>)", "a-b", Some("4caf68"));
        assert!(p.contains("<string>Claude (A &amp; &lt;B&gt;)</string>"));
        assert!(p.contains(&format!("<string>{BUNDLE_PREFIX}a-b</string>")));
        assert!(p.contains("<key>LSUIElement</key>\n\t<true/>"));
    }
}
