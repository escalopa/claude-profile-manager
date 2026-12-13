//! UI-facing operations: thin wrappers over `cpm-core` that return
//! serializable views and user-readable error strings. Generic over the
//! platform so they are tested with `FakePlatform`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use cpm_core::doctor::{self, Check};
use cpm_core::manager::{Confidence, CreateOptions, LaunchOutcome};
use cpm_core::platform::ClaudeInstall;
use cpm_core::process::Owner;
use cpm_core::signin::SignInSession;
use cpm_core::{Error, ExistingFolder, Manager, Platform, Profile, ProfileView};
use serde::Serialize;

pub type R<T> = Result<T, String>;

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[derive(Debug, Serialize)]
pub struct ProfileRow {
    #[serde(flatten)]
    pub view: ProfileView,
    pub needs_sign_in: bool,
}

#[derive(Debug, Serialize)]
pub struct InstanceRow {
    pub label: String,
    pub pid: u32,
    pub reopened_after_update: bool,
}

#[derive(Debug, Serialize)]
pub struct SuspectRow {
    pub slug: String,
    pub name: String,
    pub pid: u32,
    pub certain: bool,
}

#[derive(Debug, Serialize)]
pub struct StatusView {
    pub install: Option<ClaudeInstall>,
    pub instances: Vec<InstanceRow>,
    pub suspects: Vec<SuspectRow>,
}

#[derive(Debug, Serialize)]
pub struct SignInResult {
    pub account_id: Option<String>,
    pub signed_in: bool,
    pub reopened: Vec<String>,
    pub reopen_errors: Vec<String>,
    pub same_account_as: Vec<String>,
}

pub struct Backend<P: Platform> {
    m: Manager<P>,
    /// Sign-in flows in progress, by profile id.
    sessions: Mutex<HashMap<String, SignInSession>>,
}

#[cfg(target_os = "macos")]
const DOCK_INFO: &str = "Each coloured profile shows Claude's icon in its own colour in the Dock. \
    To do this, the profile runs from its own copy of Claude. The copy takes almost no disk space, \
    keeps Claude's signature and your sign-in, and is refreshed when Claude updates. \
    Open profiles change the next time they open.";
#[cfg(windows)]
const DOCK_INFO: &str =
    "Each coloured profile gets its own taskbar button with Claude's icon in its \
    colour. This works while this app is running. Claude itself is not changed.";
#[cfg(all(unix, not(target_os = "macos")))]
const DOCK_INFO: &str =
    "Each coloured profile gets Claude's icon in its colour in the taskbar or dock, \
    and its own entry in your app menu. Open profiles change the next time they open. \
    Claude itself is not changed.";

#[cfg(target_os = "macos")]
const LAUNCHERS: (&str, &str) = (
    "Spotlight",
    "Adds a \u{201c}Claude (Work)\u{201d} app for each profile to a Claude Profile Manager folder \
    in your Applications folder, so you can open a profile straight from Spotlight. It opens \
    the profile the same way this app does. Claude itself is not changed.",
);
#[cfg(windows)]
const LAUNCHERS: (&str, &str) = (
    "the Start menu",
    "Adds a \u{201c}Claude (Work)\u{201d} shortcut for each profile to a Claude Profile Manager \
    folder in the Start menu. It opens the profile the same way this app does. Claude itself \
    is not changed.",
);
#[cfg(all(unix, not(target_os = "macos")))]
const LAUNCHERS: (&str, &str) = (
    "your app menu",
    "Adds a \u{201c}Claude (Work)\u{201d} entry for each profile to your app menu. It opens the \
    profile the same way this app does. Claude itself is not changed.",
);

/// Settings the desktop app shows.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Settings {
    pub window_frames: bool,
    /// Frames are drawn on macOS only for now.
    pub window_frames_supported: bool,
    pub tray: bool,
    /// Where the tray lives, in the OS's own words: "menu bar" or "system tray".
    pub tray_place: String,
    pub shortcuts: bool,
    /// How the global shortcut modifiers are written, e.g. `⌥⌘` (followed by the digit).
    pub shortcut_label: String,
    /// Each coloured profile gets Claude's icon in its colour.
    pub dock_icons: bool,
    /// Where those icons show: "Dock" or "taskbar".
    pub dock_place: String,
    /// What turning them on does on this OS.
    pub dock_info: String,
    /// Each profile gets a "Claude (Name)" launcher where the OS lists apps.
    pub launchers: bool,
    /// Where they show: "Spotlight", "the Start menu" or "your app menu".
    pub launchers_place: String,
    pub launchers_info: String,
}

impl<P: Platform> Backend<P> {
    pub fn new(m: Manager<P>) -> Self {
        Self {
            m,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub fn manager(&self) -> &Manager<P> {
        &self.m
    }

    fn label(&self, o: &Owner) -> String {
        match o {
            Owner::Default => "Default".into(),
            Owner::Profile(s) => self
                .m
                .resolve(s)
                .map(|t| t.display_name().to_string())
                .unwrap_or_else(|_| s.clone()),
            Owner::Unmanaged(d) => format!("Other Claude ({})", d.display()),
        }
    }

    pub fn list(&self) -> R<Vec<ProfileRow>> {
        Ok(self
            .m
            .list()
            .map_err(e)?
            .into_iter()
            .map(|view| ProfileRow {
                needs_sign_in: self.m.needs_sign_in(&view.target),
                view,
            })
            .collect())
    }

    pub fn create(
        &self,
        name: String,
        slug: Option<String>,
        color: Option<String>,
        copy_mcp_from: Option<String>,
        adopt: bool,
    ) -> R<Profile> {
        let blank = |s: Option<String>| s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        self.m
            .create(
                &name,
                CreateOptions {
                    slug: blank(slug),
                    color: blank(color),
                    copy_mcp_from: blank(copy_mcp_from),
                    adopt,
                },
            )
            .map_err(|err| match err {
                // The CLI's `--adopt` means nothing here, the dialog has a checkbox.
                Error::DataDirExists(dir) => format!(
                    "the folder {} already exists. Tick \u{201c}Use the existing folder\u{201d} or pick another id",
                    dir.display()
                ),
                other => e(other),
            })
    }

    pub fn existing_folder(&self, name: &str, slug: Option<&str>) -> R<Option<ExistingFolder>> {
        self.m.existing_folder(name, slug).map_err(e)
    }

    pub fn settings(&self) -> R<Settings> {
        let cfg = self.m.config().map_err(e)?;
        Ok(Settings {
            window_frames: cfg.window_frames(),
            window_frames_supported: cfg!(target_os = "macos"),
            tray: cfg.tray(),
            tray_place: if cfg!(target_os = "macos") {
                "menu bar"
            } else {
                "system tray"
            }
            .to_string(),
            shortcuts: cfg.shortcuts(),
            shortcut_label: crate::shortcuts::LABEL.to_string(),
            dock_icons: cfg.dock_icons(),
            dock_place: if cfg!(target_os = "macos") {
                "Dock"
            } else {
                "taskbar"
            }
            .to_string(),
            dock_info: DOCK_INFO.to_string(),
            launchers: cfg.launchers(),
            launchers_place: LAUNCHERS.0.to_string(),
            launchers_info: LAUNCHERS.1.to_string(),
        })
    }

    pub fn set_switch(&self, key: &str, on: bool) -> R<Settings> {
        self.m
            .set_config(key, Some(if on { "on" } else { "off" }))
            .map_err(e)?;
        if key == "launchers" {
            // Setting the config hides errors writing them.
            self.m.refresh_launchers().map_err(e)?;
        }
        self.settings()
    }

    /// Points the launchers at this app wherever it is now, in case it was moved.
    pub fn refresh_launchers(&self) {
        let _ = self.m.refresh_launchers();
    }

    /// Windows: gives running profiles' windows their own taskbar group and coloured icon.
    #[cfg(windows)]
    pub fn tag_windows(&self) {
        let _ = self.m.tag_windows();
    }

    pub fn quick_list(&self) -> R<Vec<cpm_core::QuickItem>> {
        self.m.quick_list().map_err(e)
    }

    /// What the tray menu shows: whether it's on, whether to show shortcuts, the profiles.
    pub fn tray_state(&self) -> R<crate::tray::TrayState> {
        let cfg = self.m.config().map_err(e)?;
        Ok(crate::tray::TrayState {
            on: cfg.tray(),
            shortcuts: cfg.shortcuts(),
            items: if cfg.tray() {
                self.quick_list()?
            } else {
                Vec::new()
            },
        })
    }

    #[cfg(target_os = "macos")]
    pub fn frame_targets(&self) -> Vec<cpm_core::FrameTarget> {
        self.m.frame_targets().unwrap_or_default()
    }

    pub fn suggest_slug(&self, name: &str) -> R<String> {
        self.m.suggest_slug(name).map_err(e)
    }

    pub fn rename(&self, ident: &str, new_name: &str) -> R<Profile> {
        self.m.rename(ident, new_name).map_err(e)
    }

    pub fn set_color(&self, ident: &str, color: Option<&str>) -> R<Profile> {
        self.m
            .set_color(ident, color.filter(|c| !c.is_empty()))
            .map_err(e)
    }

    pub fn set_note(&self, ident: &str, note: Option<&str>) -> R<Profile> {
        self.m.set_note(ident, note).map_err(e)
    }

    /// Shell code that points a terminal at this profile's account, in the user's shell syntax.
    pub fn terminal_setup(&self, ident: &str) -> R<String> {
        let shell = cpm_core::terminal::Shell::detect(std::env::var_os("SHELL").as_deref());
        Ok(self.m.terminal_env(ident).map_err(e)?.render(shell))
    }

    pub fn delete(&self, ident: &str, purge: bool) -> R<Profile> {
        self.m.delete(ident, purge).map_err(e)
    }

    pub fn launch(&self, ident: &str) -> R<LaunchOutcome> {
        self.m.launch(ident).map_err(e)
    }

    pub fn status(&self) -> R<StatusView> {
        let s = self.m.status().map_err(e)?;
        Ok(StatusView {
            instances: s
                .instances
                .iter()
                .map(|i| InstanceRow {
                    label: self.label(&i.owner),
                    pid: i.pid,
                    reopened_after_update: i.reopened_after_update,
                })
                .collect(),
            suspects: s
                .suspects
                .iter()
                .map(|x| SuspectRow {
                    name: self.label(&Owner::Profile(x.slug.clone())),
                    slug: x.slug.clone(),
                    pid: x.default_pid,
                    certain: x.confidence == Confidence::Certain,
                })
                .collect(),
            install: s.install,
        })
    }

    pub fn doctor(&self) -> R<Vec<Check>> {
        doctor::run(&self.m).map_err(e)
    }

    pub fn fix(&self, include_possible: bool) -> R<Vec<String>> {
        self.m
            .fix(include_possible, Duration::from_secs(30))
            .map_err(e)
    }

    pub fn data_dir(&self, ident: &str) -> R<PathBuf> {
        Ok(self.m.data_dir(&self.m.resolve(ident).map_err(e)?))
    }

    // ---- sign-in ----------------------------------------------------------------

    pub fn sign_in_blockers(&self, ident: &str) -> R<Vec<InstanceRow>> {
        let (_, others) = self.m.sign_in_blockers(ident).map_err(e)?;
        Ok(others
            .iter()
            .map(|i| InstanceRow {
                label: self.label(&i.owner),
                pid: i.pid,
                reopened_after_update: i.reopened_after_update,
            })
            .collect())
    }

    /// Returns the profile id the session is stored under.
    pub fn sign_in_begin(&self, ident: &str) -> R<String> {
        let slug = self.m.resolve(ident).map_err(e)?.slug().to_string();
        if self.sessions.lock().unwrap().contains_key(&slug) {
            return Err("a sign-in for this profile is already in progress".into());
        }
        let s = self
            .m
            .begin_sign_in(&slug, Duration::from_secs(30))
            .map_err(|err| match err {
                cpm_core::Error::Running(who, pid) => format!(
                    "Claude window '{}' (pid {pid}) did not quit. Quit it yourself, then try again.",
                    self.label(&if who == "default" {
                        Owner::Default
                    } else {
                        Owner::Profile(who.clone())
                    })
                ),
                other => other.to_string(),
            })?;
        self.sessions.lock().unwrap().insert(slug.clone(), s);
        Ok(slug)
    }

    pub fn sign_in_poll(&self, slug: &str) -> R<Option<String>> {
        let sessions = self.sessions.lock().unwrap();
        let s = sessions.get(slug).ok_or("no sign-in in progress")?;
        Ok(self.m.poll_sign_in(s))
    }

    pub fn sign_in_finish(&self, slug: &str, confirmed: bool) -> R<SignInResult> {
        let s = self
            .sessions
            .lock()
            .unwrap()
            .remove(slug)
            .ok_or("no sign-in in progress")?;
        let out = self.m.finish_sign_in(s, confirmed).map_err(e)?;
        Ok(self.result(out))
    }

    pub fn sign_in_cancel(&self, slug: &str) -> R<SignInResult> {
        let s = self
            .sessions
            .lock()
            .unwrap()
            .remove(slug)
            .ok_or("no sign-in in progress")?;
        Ok(self.result(self.m.cancel_sign_in(s)))
    }

    /// Called when the app quits: never leave closed windows closed.
    pub fn cancel_all(&self) {
        let all: Vec<SignInSession> = self
            .sessions
            .lock()
            .unwrap()
            .drain()
            .map(|(_, s)| s)
            .collect();
        for s in all {
            self.m.cancel_sign_in(s);
        }
    }

    fn result(&self, out: cpm_core::signin::SignInOutcome) -> SignInResult {
        SignInResult {
            account_id: out.account_id,
            signed_in: out.signed_in,
            reopened: out.reopened.iter().map(|o| self.label(o)).collect(),
            reopen_errors: out
                .reopen_errors
                .iter()
                .map(|(o, err)| format!("{}: {err}", self.label(o)))
                .collect(),
            same_account_as: out.same_account_as,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpm_core::platform::fake::FakePlatform;

    fn backend() -> Backend<FakePlatform> {
        Backend::new(Manager::new(FakePlatform::new()).unwrap())
    }

    fn sign_in_as(b: &Backend<FakePlatform>, slug: &str, id: &str) {
        let dir = b.data_dir(slug).unwrap();
        std::fs::write(
            dir.join("config.json"),
            format!(r#"{{"lastKnownAccountUuid":"{id}"}}"#),
        )
        .unwrap();
    }

    #[test]
    fn window_frames_setting() {
        let b = backend();
        assert!(b.settings().unwrap().window_frames, "on by default");
        assert!(!b.set_switch("window-frames", false).unwrap().window_frames);
        assert!(!b.settings().unwrap().window_frames);
        assert!(b.set_switch("window-frames", true).unwrap().window_frames);
        let s = b.settings().unwrap();
        assert!(s.tray && !s.shortcuts);
        assert!(b.set_switch("shortcuts", true).unwrap().shortcuts);
        assert!(b.set_switch("bogus", true).is_err());
        let t = b.tray_state().unwrap();
        assert!(t.on && t.shortcuts);
        assert_eq!(t.items[0].slug, "default");
        assert!(!b.set_switch("tray", false).unwrap().tray);
        assert!(b.tray_state().unwrap().items.is_empty());
    }

    #[test]
    fn crud_and_rows() {
        let b = backend();
        let p = b
            .create(
                "Work".into(),
                Some("  ".into()),
                Some("".into()),
                None,
                false,
            )
            .unwrap();
        assert_eq!(
            p.slug, "work",
            "blank optional fields from the form are ignored"
        );
        let rows = b.list().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[1].needs_sign_in);
        let json = serde_json::to_value(&rows[1]).unwrap();
        assert_eq!(json["target"]["kind"], "profile");
        assert_eq!(json["target"]["slug"], "work");
        assert_eq!(json["needs_sign_in"], true);
        assert!(json["data_dir"].is_string());

        b.rename("work", "Acme").unwrap();
        b.set_color("work", Some("blue")).unwrap();
        b.set_color("work", Some("")).unwrap();
        b.set_note("work", Some(" me@acme.com ")).unwrap();
        let note = match &b.list().unwrap()[1].view.target {
            cpm_core::Target::Profile(p) => p.note.clone(),
            cpm_core::Target::Default => None,
        };
        assert_eq!(note.as_deref(), Some("me@acme.com"));
        assert!(b
            .terminal_setup("work")
            .unwrap()
            .contains("CLAUDE_CONFIG_DIR"));
        assert!(b.list().unwrap()[1].view.target.display_name() == "Acme");
        assert!(b
            .create("acme".into(), None, None, None, false)
            .unwrap_err()
            .contains("already exists"));
        b.delete("work", true).unwrap();
        assert_eq!(b.list().unwrap().len(), 1);
    }

    #[test]
    fn adopts_another_tools_folder() {
        let b = backend();
        let dir = b.m.platform().app_data_dir().unwrap().join("Claude-dev");
        std::fs::create_dir_all(&dir).unwrap();
        let found = b.existing_folder("Dev", None).unwrap().unwrap();
        assert_eq!(found.slug, "dev");
        assert!(!found.signed_in);
        // Without the checkbox a typed id that clashes says what to do in the app.
        let err = b
            .create("Dev".into(), Some("dev".into()), None, None, false)
            .unwrap_err();
        assert!(err.contains("Use the existing folder"), "{err}");
        assert!(!err.contains("--adopt"), "{err}");
        let p = b
            .create("Dev".into(), Some("dev".into()), None, None, true)
            .unwrap();
        assert_eq!(p.slug, "dev");
    }

    #[test]
    fn status_labels_use_display_names() {
        let b = backend();
        b.create("Work".into(), None, None, None, false).unwrap();
        b.launch("default").unwrap();
        b.launch("work").unwrap();
        let s = b.status().unwrap();
        let labels: Vec<&str> = s.instances.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Default", "Work"]);
    }

    #[test]
    fn sign_in_session_lifecycle() {
        let b = backend();
        b.create("Work".into(), None, None, None, false).unwrap();
        b.create("Personal".into(), None, None, None, false)
            .unwrap();
        b.launch("personal").unwrap();
        let blockers = b.sign_in_blockers("Work").unwrap();
        assert_eq!(blockers.len(), 1);
        assert_eq!(blockers[0].label, "Personal");

        let slug = b.sign_in_begin("Work").unwrap();
        assert_eq!(slug, "work");
        assert!(b
            .sign_in_begin("work")
            .unwrap_err()
            .contains("already in progress"));
        assert_eq!(b.sign_in_poll(&slug).unwrap(), None);
        sign_in_as(&b, "work", "acct-1");
        assert_eq!(b.sign_in_poll(&slug).unwrap().as_deref(), Some("acct-1"));
        let r = b.sign_in_finish(&slug, false).unwrap();
        assert!(r.signed_in);
        assert_eq!(r.reopened, ["Personal"]);
        assert!(
            b.sign_in_poll(&slug).is_err(),
            "session is gone after finish"
        );
        assert!(!b.list().unwrap()[1].needs_sign_in);
    }

    #[test]
    fn cancel_all_reopens_windows_on_quit() {
        let b = backend();
        b.create("Work".into(), None, None, None, false).unwrap();
        b.launch("default").unwrap();
        b.sign_in_begin("work").unwrap();
        assert_eq!(b.status().unwrap().instances.len(), 1);
        b.cancel_all();
        assert_eq!(b.status().unwrap().instances.len(), 2);
        assert!(b.manager().resolve("work").is_ok());
    }
}
