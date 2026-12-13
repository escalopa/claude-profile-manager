//! In-memory platform for tests: real temp directories, simulated processes.
//! Spawning a launch command behaves like Claude: one process per data dir,
//! a second launch for the same dir is "forwarded" (no new process).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::{ClaudeInstall, InstallKind, LaunchCommand, Os, Platform, ProcInfo, WindowTag};
use crate::error::{Error, Result};

pub struct FakePlatform {
    root: tempfile::TempDir,
    install: Mutex<Option<ClaudeInstall>>,
    inner: Mutex<Inner>,
    os: Mutex<Os>,
}

#[derive(Default)]
struct Inner {
    procs: Vec<ProcInfo>,
    spawned: Vec<LaunchCommand>,
    trashed: Vec<PathBuf>,
    next_pid: u32,
    clock: u64,
    /// Pids that ignore quit requests.
    stubborn: Vec<u32>,
    /// (bundle, png) pairs passed to `set_file_icon`.
    icons: Vec<(PathBuf, PathBuf)>,
    clones: Vec<PathBuf>,
    /// Pids passed to `activate`.
    activated: Vec<u32>,
    /// Whether `activate` succeeds, like macOS and Windows. Off: like Linux.
    can_activate: bool,
    tagged: Vec<(u32, WindowTag)>,
}

impl Default for FakePlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl FakePlatform {
    pub fn new() -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        let install = ClaudeInstall {
            kind: InstallKind::Custom,
            path: root.path().join("bin").join("claude"),
        };
        Self {
            root,
            install: Mutex::new(Some(install)),
            inner: Mutex::new(Inner {
                next_pid: 1000,
                clock: 1_700_000_000,
                ..Default::default()
            }),
            os: Mutex::new(Os::current()),
        }
    }

    /// Pretends to be another OS, for OS-specific logic.
    pub fn set_os(&self, os: Os) {
        *self.os.lock().unwrap() = os;
    }

    /// Bundles given a custom icon, with the PNG used.
    pub fn icons(&self) -> Vec<(PathBuf, PathBuf)> {
        self.inner.lock().unwrap().icons.clone()
    }

    /// Bundles cloned, in order.
    /// Makes `activate` work (macOS, Windows) or not (Linux, or a refusal).
    pub fn set_can_activate(&self, on: bool) {
        self.inner.lock().unwrap().can_activate = on;
    }

    pub fn activated(&self) -> Vec<u32> {
        self.inner.lock().unwrap().activated.clone()
    }

    pub fn clones(&self) -> Vec<PathBuf> {
        self.inner.lock().unwrap().clones.clone()
    }

    pub fn tagged(&self) -> Vec<(u32, WindowTag)> {
        self.inner.lock().unwrap().tagged.clone()
    }

    /// Installs a fake `Claude.app` (Info.plist with `version`, an executable) and uses it.
    pub fn install_mac_bundle(&self, version: &str) -> ClaudeInstall {
        let app = self.root.path().join("Applications").join("Claude.app");
        write_bundle(&app, version);
        let install = ClaudeInstall {
            kind: InstallKind::MacBundle,
            path: app,
        };
        self.set_install(Some(install.clone()));
        install
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    pub fn set_install(&self, install: Option<ClaudeInstall>) {
        *self.install.lock().unwrap() = install;
    }

    pub fn advance(&self, secs: u64) {
        self.inner.lock().unwrap().clock += secs;
    }

    pub fn spawned(&self) -> Vec<LaunchCommand> {
        self.inner.lock().unwrap().spawned.clone()
    }

    pub fn trashed(&self) -> Vec<PathBuf> {
        self.inner.lock().unwrap().trashed.clone()
    }

    pub fn procs(&self) -> Vec<ProcInfo> {
        self.inner.lock().unwrap().procs.clone()
    }

    /// Adds an arbitrary process (e.g. a Claude started outside the tool).
    pub fn add_process(&self, exe: Option<PathBuf>, args: &[&str]) -> u32 {
        let mut i = self.inner.lock().unwrap();
        i.next_pid += 1;
        let pid = i.next_pid;
        let started_at = i.clock;
        i.procs.push(ProcInfo {
            pid,
            exe,
            args: args.iter().map(|s| s.to_string()).collect(),
            started_at,
        });
        pid
    }

    /// Adds a Claude main process as the detected install would show it.
    pub fn add_claude(&self, args: &[&str]) -> u32 {
        let exe = self
            .install
            .lock()
            .unwrap()
            .as_ref()
            .map(|i| i.executable());
        let mut full = vec!["claude"];
        full.extend_from_slice(args);
        self.add_process(exe, &full)
    }

    pub fn kill(&self, pid: u32) {
        self.inner.lock().unwrap().procs.retain(|p| p.pid != pid);
    }

    pub fn make_stubborn(&self, pid: u32) {
        self.inner.lock().unwrap().stubborn.push(pid);
    }
}

/// Writes a minimal app bundle: `Contents/Info.plist` and `Contents/MacOS/Claude`.
pub fn write_bundle(app: &Path, version: &str) {
    let contents = app.join("Contents");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    std::fs::write(
        contents.join("Info.plist"),
        format!("<plist><dict><key>CFBundleVersion</key><string>{version}</string></dict></plist>"),
    )
    .unwrap();
    std::fs::write(contents.join("MacOS").join("Claude"), "").unwrap();
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

/// The bundle passed to `open -a`, if any.
fn opened_bundle(args: &[std::ffi::OsString]) -> Option<PathBuf> {
    let i = args.iter().position(|a| a == "-a")?;
    args.get(i + 1).map(PathBuf::from)
}

fn data_dir_arg(args: &[std::ffi::OsString]) -> Option<String> {
    args.iter()
        .filter_map(|a| a.to_str())
        .find_map(|a| a.strip_prefix("--user-data-dir=").map(str::to_string))
}

impl Platform for FakePlatform {
    fn os(&self) -> Os {
        *self.os.lock().unwrap()
    }

    fn app_data_dir(&self) -> Result<PathBuf> {
        Ok(self.root.path().join("appdata"))
    }

    fn cpm_data_dir(&self) -> Result<PathBuf> {
        Ok(self.root.path().join("cpm"))
    }

    fn detect_claude(&self) -> Option<ClaudeInstall> {
        self.install.lock().unwrap().clone()
    }

    fn spawn(&self, cmd: &LaunchCommand) -> Result<()> {
        let exe = match opened_bundle(&cmd.args) {
            Some(app) => app.join("Contents/MacOS/Claude"),
            None => self
                .detect_claude()
                .map(|i| i.executable())
                .ok_or_else(|| Error::Launch("no install".into()))?,
        };
        let dir = data_dir_arg(&cmd.args);
        let mut i = self.inner.lock().unwrap();
        i.spawned.push(cmd.clone());
        // `open -a` without `-n` only brings a running copy of that app forward.
        let via_open = opened_bundle(&cmd.args).is_some();
        let new_instance = cmd.args.iter().any(|a| a == "-n");
        if via_open && !new_instance && i.procs.iter().any(|p| p.exe.as_ref() == Some(&exe)) {
            return Ok(());
        }
        // Like Electron's single-instance lock: one process per data dir, whichever
        // bundle it runs from.
        let running = i.procs.iter().any(|p| {
            p.exe.is_some()
                && p.args
                    .iter()
                    .find_map(|a| a.strip_prefix("--user-data-dir=").map(str::to_string))
                    == dir
        });
        if !running {
            i.next_pid += 1;
            let pid = i.next_pid;
            let started_at = i.clock;
            let mut args = vec!["claude".to_string()];
            args.extend(dir.map(|d| format!("--user-data-dir={d}")));
            i.procs.push(ProcInfo {
                pid,
                exe: Some(exe),
                args,
                started_at,
            });
        }
        Ok(())
    }

    fn processes(&self) -> Vec<ProcInfo> {
        self.procs()
    }

    fn quit(&self, pid: u32) -> Result<()> {
        let mut i = self.inner.lock().unwrap();
        if !i.stubborn.contains(&pid) {
            i.procs.retain(|p| p.pid != pid);
        }
        Ok(())
    }

    fn trash(&self, path: &Path) -> Result<()> {
        if path.is_dir() {
            std::fs::remove_dir_all(path).unwrap();
        } else if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
        self.inner.lock().unwrap().trashed.push(path.to_path_buf());
        Ok(())
    }

    fn clone_app(&self, src: &Path, dst: &Path) -> Result<()> {
        if dst.exists() {
            std::fs::remove_dir_all(dst).unwrap();
        }
        copy_dir(src, dst);
        self.inner.lock().unwrap().clones.push(dst.to_path_buf());
        Ok(())
    }

    fn set_file_icon(&self, path: &Path, png: &Path) -> Result<()> {
        assert!(png.is_file(), "icon {png:?} should exist");
        self.inner
            .lock()
            .unwrap()
            .icons
            .push((path.to_path_buf(), png.to_path_buf()));
        Ok(())
    }

    fn launcher_dir(&self) -> Option<PathBuf> {
        Some(self.root.path().join("applications"))
    }

    fn self_exe(&self) -> Option<PathBuf> {
        Some(self.root.path().join("bin").join("cpm"))
    }

    /// Writes the arguments into the file, so tests can read what a shortcut runs.
    fn create_shortcut(
        &self,
        shortcut: &Path,
        target: &Path,
        args: &str,
        icon: &Path,
    ) -> Result<()> {
        assert!(icon.is_file(), "icon {icon:?} should exist");
        std::fs::write(
            shortcut,
            format!("{}\n{args}\n{}", target.display(), icon.display()),
        )
        .unwrap();
        Ok(())
    }

    fn activate(&self, pid: u32) -> Result<bool> {
        let mut inner = self.inner.lock().unwrap();
        inner.activated.push(pid);
        Ok(inner.can_activate && inner.procs.iter().any(|p| p.pid == pid))
    }

    fn tag_windows(&self, pid: u32, tag: &WindowTag) -> Result<()> {
        self.inner.lock().unwrap().tagged.push((pid, tag.clone()));
        Ok(())
    }

    fn now(&self) -> u64 {
        self.inner.lock().unwrap().clock
    }

    fn sleep(&self, d: std::time::Duration) {
        self.advance(d.as_secs().max(1));
    }
}
