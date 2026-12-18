//! The operations both front-ends expose. The CLI and the UI call these and
//! only format the results.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;

use crate::account;
use crate::error::{Error, IoContext, Result};
use crate::launch;
use crate::model::{
    color_hex, validate_color, Config, LaunchRecord, Profile, Registry, State, Target, DEFAULT_SLUG,
};
use crate::paths;
use crate::platform::{ClaudeInstall, LaunchCommand, Os, Platform};
use crate::process::{self, Instance, Owner, REOPENED_AFTER_UPDATE};
use crate::slug;
use crate::store::Store;

const REGISTRY: &str = "profiles.json";
const STATE: &str = "state.json";
const CONFIG: &str = "config.json";
/// How many profiles get a quick-switch shortcut (1 to 9).
pub const SHORTCUT_SLOTS: usize = 9;

/// One entry of [`Manager::quick_list`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuickItem {
    pub slug: String,
    pub name: String,
    /// Hex colour without `#`, if the profile has one.
    pub color: Option<String>,
    pub note: Option<String>,
    pub running: bool,
    /// 1 to 9 for the first nine entries, used by the global shortcuts.
    pub shortcut: Option<u8>,
}

/// Longest note a profile can carry, in characters.
pub const NOTE_MAX: usize = 80;

/// Overrides Claude detection, mainly for tests.
pub const ENV_CLAUDE_PATH: &str = "CPM_CLAUDE_PATH";

/// Claude's MCP server config; the only file `--copy-mcp-from` copies.
const MCP_CONFIG: &str = "claude_desktop_config.json";

/// A default instance that started this soon after a profile launch, while that
/// profile is gone, is reported as a *possible* update relaunch.
const RELAUNCH_WINDOW_SECS: u64 = 15 * 60;

#[derive(Debug, Clone, Default)]
pub struct CreateOptions {
    pub slug: Option<String>,
    pub color: Option<String>,
    /// Copy the MCP server config from another profile (or "default") once.
    pub copy_mcp_from: Option<String>,
    /// Use an existing `Claude-<slug>` folder instead of refusing.
    pub adopt: bool,
}

/// See [`Manager::existing_folder`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExistingFolder {
    /// The id that uses this folder.
    pub slug: String,
    /// The folder, spelled as on disk (another tool may have written `Claude-Dev`).
    pub path: PathBuf,
    /// Whether Claude is signed in there.
    pub signed_in: bool,
}

/// `path` with its last part spelled as on disk. Case-insensitive file systems find
/// `Claude-dev` when the folder is `Claude-Dev`.
fn on_disk_name(path: &Path) -> PathBuf {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return path.to_path_buf();
    };
    let name = name.to_string_lossy();
    fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name())
        .find(|n| n.to_string_lossy().eq_ignore_ascii_case(&name))
        .map_or_else(|| path.to_path_buf(), |n| parent.join(n))
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileView {
    pub target: Target,
    pub data_dir: PathBuf,
    /// `None` for the default profile (it uses `~/.claude`).
    pub code_dir: Option<PathBuf>,
    pub running: Vec<Instance>,
    pub account_id: Option<String>,
}

impl ProfileView {
    pub fn slug(&self) -> &str {
        self.target.slug()
    }
    pub fn is_running(&self) -> bool {
        !self.running.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Claude marked the default instance `--reopened-after-update`.
    Certain,
    /// Timing only.
    Possible,
}

/// A profile that seems to have been relaunched by an update as the default instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelaunchSuspect {
    pub slug: String,
    pub default_pid: u32,
    pub confidence: Confidence,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub install: Option<ClaudeInstall>,
    pub instances: Vec<Instance>,
    pub suspects: Vec<RelaunchSuspect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchOutcome {
    Started,
    /// It was already running; Claude brings its window to the front.
    Focused,
}

pub struct Manager<P: Platform> {
    pub(crate) platform: P,
    pub(crate) store: Store,
    app_data: PathBuf,
}

impl<P: Platform> Manager<P> {
    pub fn new(platform: P) -> Result<Self> {
        let store = Store::new(platform.cpm_data_dir()?);
        let app_data = platform.app_data_dir()?;
        Ok(Self {
            platform,
            store,
            app_data,
        })
    }

    pub fn platform(&self) -> &P {
        &self.platform
    }

    pub fn home(&self) -> &Path {
        self.store.dir()
    }

    // ---- paths ---------------------------------------------------------------

    pub fn default_data_dir(&self) -> PathBuf {
        self.app_data.join("Claude")
    }

    pub fn data_dir(&self, target: &Target) -> PathBuf {
        match target {
            Target::Default => self.default_data_dir(),
            Target::Profile(p) => self.app_data.join(format!("Claude-{}", p.slug)),
        }
    }

    pub fn code_dir(&self, target: &Target) -> Option<PathBuf> {
        match target {
            Target::Default => None,
            Target::Profile(p) => Some(self.profile_home(&p.slug).join("claude-code")),
        }
    }

    pub(crate) fn profile_home(&self, slug: &str) -> PathBuf {
        self.store.dir().join("profiles").join(slug)
    }

    // ---- config --------------------------------------------------------------

    pub fn config(&self) -> Result<Config> {
        self.store.read(CONFIG)
    }

    pub fn set_config(&self, key: &str, value: Option<&str>) -> Result<Config> {
        let _lock = self.store.lock()?;
        let mut cfg: Config = self.store.read(CONFIG)?;
        match key {
            "claude-path" => cfg.claude_path = value.map(PathBuf::from),
            "window-frames" => cfg.window_frames = value.map(parse_on_off).transpose()?,
            "tray" => cfg.tray = value.map(parse_on_off).transpose()?,
            "shortcuts" => cfg.shortcuts = value.map(parse_on_off).transpose()?,
            "dock-icons" => cfg.dock_icons = value.map(parse_on_off).transpose()?,
            "launchers" => cfg.launchers = value.map(parse_on_off).transpose()?,
            other => return Err(Error::UnknownConfigKey(other.to_string())),
        }
        self.store.write(CONFIG, &cfg)?;
        drop(_lock);
        if key == "dock-icons" || key == "launchers" {
            self.refresh_os();
        }
        Ok(cfg)
    }

    /// Running profile windows to outline, one entry per process: profiles
    /// with a colour, while the `window-frames` setting is on. The default
    /// profile has no colour and is never framed.
    pub fn frame_targets(&self) -> Result<Vec<FrameTarget>> {
        if !self.config()?.window_frames() {
            return Ok(Vec::new());
        }
        let reg = self.registry()?;
        Ok(self
            .instances_with(&reg)
            .into_iter()
            .filter_map(|i| {
                let Owner::Profile(slug) = &i.owner else {
                    return None;
                };
                let p = reg.profiles.iter().find(|p| &p.slug == slug)?;
                let color = color_hex(p.color.as_deref()?)?;
                Some(FrameTarget {
                    pid: i.pid,
                    color: color.to_string(),
                    label: p.name.clone(),
                })
            })
            .collect())
    }

    /// Profiles in list order for quick switching (tray menu, global shortcuts): the
    /// default first, then each profile. The first [`SHORTCUT_SLOTS`] get a shortcut number.
    /// Cheap enough to poll: reads no account data.
    pub fn quick_list(&self) -> Result<Vec<QuickItem>> {
        let reg = self.registry()?;
        let instances = self.instances_with(&reg);
        let mut targets = vec![Target::Default];
        targets.extend(reg.profiles.into_iter().map(Target::Profile));
        Ok(targets
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let owner = owner_of(&t);
                let (color, note) = match &t {
                    Target::Profile(p) => (
                        p.color.as_deref().and_then(color_hex).map(str::to_string),
                        p.note.clone(),
                    ),
                    Target::Default => (None, None),
                };
                QuickItem {
                    slug: t.slug().to_string(),
                    name: t.display_name().to_string(),
                    color,
                    note,
                    running: instances.iter().any(|x| x.owner == owner),
                    shortcut: (i < SHORTCUT_SLOTS).then(|| i as u8 + 1),
                }
            })
            .collect())
    }

    /// `CPM_CLAUDE_PATH` > `claude-path` setting > auto-detection.
    pub fn install(&self) -> Option<ClaudeInstall> {
        if let Some(p) = std::env::var_os(ENV_CLAUDE_PATH).filter(|v| !v.is_empty()) {
            return Some(ClaudeInstall::custom(PathBuf::from(p)));
        }
        if let Some(p) = self.config().ok().and_then(|c| c.claude_path) {
            return Some(ClaudeInstall::custom(p));
        }
        self.platform.detect_claude()
    }

    pub(crate) fn require_install(&self) -> Result<ClaudeInstall> {
        self.install().ok_or(Error::ClaudeNotFound)
    }

    // ---- registry ------------------------------------------------------------

    pub(crate) fn registry(&self) -> Result<Registry> {
        self.store.read(REGISTRY)
    }

    /// Finds a profile by id or by display name (case-insensitive). "default"
    /// is the normal Claude install.
    pub fn resolve(&self, ident: &str) -> Result<Target> {
        let ident = ident.trim();
        if names_eq(ident, DEFAULT_SLUG) {
            return Ok(Target::Default);
        }
        let reg = self.registry()?;
        reg.profiles
            .iter()
            .find(|p| p.slug == ident)
            .or_else(|| reg.profiles.iter().find(|p| names_eq(&p.name, ident)))
            .cloned()
            .map(Target::Profile)
            .ok_or_else(|| Error::NotFound(ident.to_string()))
    }

    pub fn list(&self) -> Result<Vec<ProfileView>> {
        let reg = self.registry()?;
        let instances = self.instances_with(&reg);
        let mut targets = vec![Target::Default];
        targets.extend(reg.profiles.into_iter().map(Target::Profile));
        Ok(targets
            .into_iter()
            .map(|t| self.view(t, &instances))
            .collect())
    }

    fn view(&self, target: Target, instances: &[Instance]) -> ProfileView {
        let owner = owner_of(&target);
        let data_dir = self.data_dir(&target);
        ProfileView {
            code_dir: self.code_dir(&target),
            running: instances
                .iter()
                .filter(|i| i.owner == owner)
                .cloned()
                .collect(),
            account_id: account::account_id(&data_dir),
            data_dir,
            target,
        }
    }

    pub fn get(&self, ident: &str) -> Result<ProfileView> {
        let target = self.resolve(ident)?;
        let instances = self.instances()?;
        Ok(self.view(target, &instances))
    }

    pub fn create(&self, name: &str, opts: CreateOptions) -> Result<Profile> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyName);
        }
        if let Some(c) = &opts.color {
            validate_color(c)?;
        }
        let copy_from = opts
            .copy_mcp_from
            .as_deref()
            .map(|i| self.resolve(i))
            .transpose()?;

        let _lock = self.store.lock()?;
        let mut reg = self.registry()?;
        if names_eq(name, DEFAULT_SLUG) || reg.profiles.iter().any(|p| names_eq(&p.name, name)) {
            return Err(Error::NameTaken(name.to_string()));
        }
        let slug = match &opts.slug {
            Some(s) => {
                slug::validate(s)?;
                s.clone()
            }
            // Adopting takes the name's own id, so `--adopt` finds the folder another
            // tool made for that name instead of stepping around it.
            None => match slug::slugify(name) {
                Some(s) if opts.adopt && !reg.profiles.iter().any(|p| p.slug == s) => s,
                base => self.unique_slug(&reg, base),
            },
        };
        if reg.profiles.iter().any(|p| p.slug == slug) {
            return Err(Error::SlugTaken(slug));
        }

        let profile = Profile {
            slug: slug.clone(),
            name: name.to_string(),
            color: opts.color,
            created_at: Utc::now(),
            note: None,
            signed_in_at: None,
        };
        let target = Target::Profile(profile.clone());
        let data_dir = self.data_dir(&target);
        if data_dir.exists() && !opts.adopt {
            return Err(Error::DataDirExists(data_dir));
        }
        fs::create_dir_all(&data_dir).at(&data_dir)?;
        let code_dir = self.code_dir(&target).expect("profiles have a code dir");
        fs::create_dir_all(&code_dir).at(&code_dir)?;

        if let Some(src) = copy_from {
            let from = self.data_dir(&src).join(MCP_CONFIG);
            if from.is_file() {
                let to = data_dir.join(MCP_CONFIG);
                fs::copy(&from, &to).at(&to)?;
            }
        }

        reg.profiles.push(profile.clone());
        self.store.write(REGISTRY, &reg)?;
        drop(_lock);
        self.refresh_os();
        Ok(profile)
    }

    /// A data folder that already exists for this name or id but belongs to no profile,
    /// for example one another profile tool made. `slug` is the id the user typed,
    /// otherwise the name's id is used before `create` would make it unique. Creating
    /// with that id and `adopt` uses the folder, with its chats and sign-in.
    pub fn existing_folder(
        &self,
        name: &str,
        slug: Option<&str>,
    ) -> Result<Option<ExistingFolder>> {
        let slug = match slug.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => s.to_string(),
            None => match slug::slugify(name.trim()) {
                Some(s) => s,
                None => return Ok(None),
            },
        };
        if slug::validate(&slug).is_err()
            || self.registry()?.profiles.iter().any(|p| p.slug == slug)
        {
            return Ok(None);
        }
        let dir = self.app_data.join(format!("Claude-{slug}"));
        if !dir.is_dir() {
            return Ok(None);
        }
        Ok(Some(ExistingFolder {
            signed_in: account::account_id(&dir).is_some(),
            path: on_disk_name(&dir),
            slug,
        }))
    }

    /// The id `create` would pick for this name right now, for showing it
    /// while the user types. Empty for a blank name.
    pub fn suggest_slug(&self, name: &str) -> Result<String> {
        if name.trim().is_empty() {
            return Ok(String::new());
        }
        let reg = self.registry()?;
        Ok(self.unique_slug(&reg, slug::slugify(name)))
    }

    /// Picks a slug not used by a profile or an existing folder, so a profile
    /// called "Dev" never lands in another app's `Claude-Dev` folder.
    fn unique_slug(&self, reg: &Registry, base: Option<String>) -> String {
        let free = |s: &str| {
            !reg.profiles.iter().any(|p| p.slug == s)
                && !self.app_data.join(format!("Claude-{s}")).exists()
        };
        let base = base.unwrap_or_else(|| "profile".to_string());
        if free(&base) {
            return base;
        }
        (2..)
            .map(|n| {
                let suffix = format!("-{n}");
                let keep = slug::MAX_LEN - suffix.len();
                format!("{}{suffix}", &base[..base.len().min(keep)])
            })
            .find(|s| free(s))
            .expect("infinite candidates")
    }

    /// Changes the display name only. Paths, sessions and Claude Code
    /// credentials (keyed by path) are unaffected.
    pub fn rename(&self, ident: &str, new_name: &str) -> Result<Profile> {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err(Error::EmptyName);
        }
        let slug = match self.resolve(ident)? {
            Target::Default => return Err(Error::DefaultImmutable("renamed")),
            Target::Profile(p) => p.slug,
        };
        let _lock = self.store.lock()?;
        let mut reg = self.registry()?;
        if names_eq(new_name, DEFAULT_SLUG)
            || reg
                .profiles
                .iter()
                .any(|p| p.slug != slug && names_eq(&p.name, new_name))
        {
            return Err(Error::NameTaken(new_name.to_string()));
        }
        let p = reg
            .profiles
            .iter_mut()
            .find(|p| p.slug == slug)
            .ok_or_else(|| Error::NotFound(ident.to_string()))?;
        p.name = new_name.to_string();
        let out = p.clone();
        self.store.write(REGISTRY, &reg)?;
        drop(_lock);
        self.refresh_os();
        Ok(out)
    }

    pub fn set_color(&self, ident: &str, color: Option<&str>) -> Result<Profile> {
        if let Some(c) = color {
            validate_color(c)?;
        }
        self.update_profile(ident, |p| p.color = color.map(str::to_string))
    }

    /// Sets the user's own label for a profile, such as the account's email. Empty clears it.
    pub fn set_note(&self, ident: &str, note: Option<&str>) -> Result<Profile> {
        let note = note.map(str::trim).filter(|n| !n.is_empty());
        if let Some(n) = note {
            if n.chars().count() > NOTE_MAX {
                return Err(Error::NoteTooLong(NOTE_MAX));
            }
        }
        self.update_profile(ident, |p| p.note = note.map(str::to_string))
    }

    fn update_profile(&self, ident: &str, f: impl FnOnce(&mut Profile)) -> Result<Profile> {
        let slug = match self.resolve(ident)? {
            Target::Default => return Err(Error::DefaultImmutable("changed")),
            Target::Profile(p) => p.slug,
        };
        let _lock = self.store.lock()?;
        let mut reg = self.registry()?;
        let p = reg
            .profiles
            .iter_mut()
            .find(|p| p.slug == slug)
            .ok_or_else(|| Error::NotFound(ident.to_string()))?;
        f(p);
        let out = p.clone();
        self.store.write(REGISTRY, &reg)?;
        drop(_lock);
        // A new colour needs new icons.
        self.refresh_os();
        Ok(out)
    }

    /// Removes a profile. Refuses while it runs. Data goes to the OS trash
    /// unless `purge` is set.
    pub fn delete(&self, ident: &str, purge: bool) -> Result<Profile> {
        let profile = match self.resolve(ident)? {
            Target::Default => return Err(Error::DefaultImmutable("deleted")),
            Target::Profile(p) => p,
        };
        let target = Target::Profile(profile.clone());
        // Includes its coloured copy of Claude running without the profile (macOS).
        if let Some(i) = self
            .instances()?
            .into_iter()
            .find(|i| i.owner == owner_of(&target) || i.app.as_ref() == Some(&profile.slug))
        {
            return Err(Error::Running(profile.name.clone(), i.pid));
        }
        let _lock = self.store.lock()?;
        for dir in [self.data_dir(&target), self.profile_home(&profile.slug)] {
            if !dir.exists() {
                continue;
            }
            if purge {
                fs::remove_dir_all(&dir).at(&dir)?;
            } else {
                self.platform.trash(&dir)?;
            }
        }
        let mut reg = self.registry()?;
        reg.profiles.retain(|p| p.slug != profile.slug);
        self.store.write(REGISTRY, &reg)?;
        let mut state: State = self.store.read(STATE)?;
        if state.launches.remove(&profile.slug).is_some() {
            self.store.write(STATE, &state)?;
        }
        drop(_lock);
        self.refresh_os();
        Ok(profile)
    }

    // ---- processes -----------------------------------------------------------

    pub fn instances(&self) -> Result<Vec<Instance>> {
        Ok(self.instances_with(&self.registry()?))
    }

    pub(crate) fn instances_with(&self, reg: &Registry) -> Vec<Instance> {
        let Some(install) = self.install() else {
            return Vec::new();
        };
        let procs = self.platform.processes();
        let default_dir = self.default_data_dir();
        let dirs: Vec<(String, PathBuf)> = reg
            .profiles
            .iter()
            .map(|p| (p.slug.clone(), self.data_dir(&Target::Profile(p.clone()))))
            .collect();
        let owns = |e: &Path| install.owns_executable(e) || self.app_of(e).is_some();
        let mut out: Vec<Instance> = process::claude_mains(&procs, owns)
            .map(|(p, dir)| {
                let owner = match dir {
                    None => Owner::Default,
                    Some(d) if paths::same(&d, &default_dir) => Owner::Default,
                    Some(d) => dirs
                        .iter()
                        .find(|(_, pd)| paths::same(&d, pd))
                        .map(|(s, _)| Owner::Profile(s.clone()))
                        .unwrap_or(Owner::Unmanaged(d)),
                };
                Instance {
                    owner,
                    pid: p.pid,
                    started_at: p.started_at,
                    reopened_after_update: p.args.iter().any(|a| a == REOPENED_AFTER_UPDATE),
                    app: p.exe.as_deref().and_then(|e| self.app_of(e)),
                }
            })
            .collect();
        out.sort_by_key(|i| (i.started_at, i.pid));
        out
    }

    pub fn status(&self) -> Result<Status> {
        let instances = self.instances()?;
        let state: State = self.store.read(STATE)?;
        let suspects = find_suspects(&instances, &state);
        Ok(Status {
            install: self.install(),
            instances,
            suspects,
        })
    }

    /// The environment that points a terminal (and the `claude` CLI) at a profile's
    /// Claude Code account.
    pub fn terminal_env(&self, ident: &str) -> Result<crate::terminal::TerminalEnv> {
        let target = self.resolve(ident)?;
        let code_dir = self.code_dir(&target);
        if let Some(dir) = &code_dir {
            // Profiles made before their first launch may not have it yet.
            fs::create_dir_all(dir).at(dir)?;
        }
        Ok(crate::terminal::TerminalEnv::new(
            target.slug(),
            code_dir.as_deref().map(|d| d.as_os_str()),
        ))
    }

    /// Starts a profile, or brings it to the front if it is already running.
    pub fn launch(&self, ident: &str) -> Result<LaunchOutcome> {
        let target = self.resolve(ident)?;
        self.launch_target(&target)
    }

    pub fn launch_target(&self, target: &Target) -> Result<LaunchOutcome> {
        let install = self.require_install()?;
        let owner = owner_of(target);
        let running = self.instances()?.into_iter().find(|i| i.owner == owner);
        if let Some(i) = &running {
            if self.bring_forward(i)? {
                return Ok(LaunchOutcome::Focused);
            }
        }
        let was_running = running.is_some();
        let data_dir = self.data_dir(target);
        let code_dir = self.code_dir(target);
        if let Target::Profile(_) = target {
            fs::create_dir_all(&data_dir).at(&data_dir)?;
            if let Some(c) = &code_dir {
                fs::create_dir_all(c).at(c)?;
            }
        }
        let dock = self.dock_launch(target, &install, was_running)?;
        let mut cmd = match target {
            Target::Default => launch::build(&dock.install, None, None),
            Target::Profile(_) => {
                launch::build(&dock.install, Some(&data_dir), code_dir.as_deref())
            }
        };
        cmd.args.extend(dock.args);
        cmd.env.extend(dock.env);
        self.platform.spawn(&cmd)?;
        if let Target::Profile(p) = target {
            let _lock = self.store.lock()?;
            let mut state: State = self.store.read(STATE)?;
            state.launches.insert(
                p.slug.clone(),
                LaunchRecord {
                    launched_at: self.platform.now(),
                },
            );
            self.store.write(STATE, &state)?;
        }
        Ok(if was_running {
            LaunchOutcome::Focused
        } else {
            LaunchOutcome::Started
        })
    }

    /// Brings a running instance to the front without starting Claude again. `false` means
    /// launching again is the way to do it (Claude forwards a second start to the first).
    ///
    /// On macOS a second start is never right: Claude keeps no lock there, so it would run a
    /// second copy on the same data folder. If activating by pid is refused, the instance's
    /// own app is opened instead, which brings that app forward. Only a Claude that doesn't
    /// run from an app bundle is started again.
    fn bring_forward(&self, instance: &Instance) -> Result<bool> {
        if self.platform.activate(instance.pid)? {
            return Ok(true);
        }
        if self.platform.os() != Os::Macos {
            return Ok(false);
        }
        let app = self
            .platform
            .processes()
            .into_iter()
            .find(|p| p.pid == instance.pid)
            .and_then(|p| p.exe)
            .and_then(|exe| bundle_of(&exe));
        // An executable outside an app bundle (a custom path) is started directly, as on
        // other systems.
        let Some(app) = app else {
            return Ok(false);
        };
        self.platform.spawn(&LaunchCommand {
            program: "/usr/bin/open".into(),
            args: vec!["-a".into(), app.into()],
            env: Vec::new(),
            wait: true,
        })?;
        Ok(true)
    }

    /// Re-starts an instance that was quit (used after sign-in and by `fix`).
    pub fn relaunch(&self, instance: &Instance) -> Result<()> {
        match &instance.owner {
            Owner::Default => self.launch_target(&Target::Default).map(|_| ()),
            Owner::Profile(slug) => self.launch(slug).map(|_| ()),
            Owner::Unmanaged(dir) => {
                let install = self.require_install()?;
                self.platform
                    .spawn(&launch::build(&install, Some(dir), None))
            }
        }
    }

    /// Asks instances to quit and waits up to `timeout`. Returns those still running.
    pub fn quit_and_wait(
        &self,
        instances: &[Instance],
        timeout: Duration,
    ) -> Result<Vec<Instance>> {
        for i in instances {
            // An instance may exit between listing and quitting; that's fine.
            let _ = self.platform.quit(i.pid);
        }
        let deadline = self.platform.now() + timeout.as_secs();
        loop {
            let alive: Vec<u32> = self.platform.processes().iter().map(|p| p.pid).collect();
            let remaining: Vec<Instance> = instances
                .iter()
                .filter(|i| alive.contains(&i.pid))
                .cloned()
                .collect();
            if remaining.is_empty() || self.platform.now() >= deadline {
                return Ok(remaining);
            }
            self.platform.sleep(Duration::from_millis(500));
        }
    }

    // ---- sign-in ---------------------------------------------------------------

    /// Claude instances that could receive another profile's sign-in link.
    pub fn sign_in_blockers(&self, ident: &str) -> Result<(Target, Vec<Instance>)> {
        let target = self.resolve(ident)?;
        let owner = owner_of(&target);
        let others = self
            .instances()?
            .into_iter()
            .filter(|i| i.owner != owner)
            .collect();
        Ok((target, others))
    }

    pub fn account_id(&self, target: &Target) -> Option<String> {
        account::account_id(&self.data_dir(target))
    }

    pub fn mark_signed_in(&self, ident: &str) -> Result<Option<Profile>> {
        match self.resolve(ident)? {
            Target::Default => Ok(None),
            Target::Profile(_) => self
                .update_profile(ident, |p| p.signed_in_at = Some(Utc::now()))
                .map(Some),
        }
    }

    /// Profiles that were never signed in through `login`.
    pub fn needs_sign_in(&self, target: &Target) -> bool {
        match target {
            Target::Default => false,
            Target::Profile(p) => p.signed_in_at.is_none() && self.account_id(target).is_none(),
        }
    }

    // ---- update relaunch repair -----------------------------------------------

    /// Quits default instances that are really update-relaunched profiles and
    /// starts those profiles again. Returns the profiles relaunched.
    pub fn fix(&self, include_possible: bool, timeout: Duration) -> Result<Vec<String>> {
        let status = self.status()?;
        let chosen: Vec<&RelaunchSuspect> = status
            .suspects
            .iter()
            .filter(|s| include_possible || s.confidence == Confidence::Certain)
            .collect();
        let mut pids: Vec<u32> = chosen.iter().map(|s| s.default_pid).collect();
        pids.sort_unstable();
        pids.dedup();
        let to_quit: Vec<Instance> = status
            .instances
            .iter()
            .filter(|i| pids.contains(&i.pid))
            .cloned()
            .collect();
        let stuck = self.quit_and_wait(&to_quit, timeout)?;
        if let Some(i) = stuck.first() {
            return Err(Error::Running(DEFAULT_SLUG.into(), i.pid));
        }
        let mut done = Vec::new();
        for s in chosen {
            if !done.contains(&s.slug) {
                self.launch(&s.slug)?;
                done.push(s.slug.clone());
            }
        }
        Ok(done)
    }
}

/// Case-insensitive for every script (names may be "Работа" or "仕事").
fn names_eq(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn owner_of(target: &Target) -> Owner {
    match target {
        Target::Default => Owner::Default,
        Target::Profile(p) => Owner::Profile(p.slug.clone()),
    }
}

fn find_suspects(instances: &[Instance], state: &State) -> Vec<RelaunchSuspect> {
    let mut out = Vec::new();
    // A profile's own copy of Claude running without its profile can only be an update
    // relaunch (macOS coloured Dock icons).
    for d in instances.iter().filter(|i| i.owner == Owner::Default) {
        if let Some(slug) = &d.app {
            out.push(RelaunchSuspect {
                slug: slug.clone(),
                default_pid: d.pid,
                confidence: Confidence::Certain,
            });
        }
    }
    for (slug, rec) in &state.launches {
        let running = instances
            .iter()
            .any(|i| i.owner == Owner::Profile(slug.clone()));
        if running {
            continue;
        }
        for d in instances
            .iter()
            .filter(|i| i.owner == Owner::Default && i.app.is_none())
        {
            if d.started_at < rec.launched_at {
                continue;
            }
            let confidence = if d.reopened_after_update {
                Confidence::Certain
            } else if d.started_at - rec.launched_at <= RELAUNCH_WINDOW_SECS {
                Confidence::Possible
            } else {
                continue;
            };
            out.push(RelaunchSuspect {
                slug: slug.clone(),
                default_pid: d.pid,
                confidence,
            });
        }
    }
    out
}

/// A running profile window the desktop app outlines in the profile colour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FrameTarget {
    pub pid: u32,
    /// RGB hex without `#`.
    pub color: String,
    pub label: String,
}

fn parse_on_off(v: &str) -> Result<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Ok(true),
        "off" | "false" | "no" | "0" => Ok(false),
        _ => Err(Error::InvalidConfigValue {
            key: "window-frames".into(),
            value: v.into(),
            expected: "on or off",
        }),
    }
}

/// The `.app` bundle an executable belongs to (`…/Claude.app/Contents/MacOS/Claude`).
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|a| a.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}
