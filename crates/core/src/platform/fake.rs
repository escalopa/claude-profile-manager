//! In-memory platform for tests: real temp directories, simulated processes.
//! Spawning a launch command behaves like Claude: one process per data dir,
//! a second launch for the same dir is "forwarded" (no new process).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::{ClaudeInstall, InstallKind, LaunchCommand, Os, Platform, ProcInfo};
use crate::error::{Error, Result};

pub struct FakePlatform {
    root: tempfile::TempDir,
    install: Mutex<Option<ClaudeInstall>>,
    inner: Mutex<Inner>,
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
        }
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

fn data_dir_arg(args: &[std::ffi::OsString]) -> Option<String> {
    args.iter()
        .filter_map(|a| a.to_str())
        .find_map(|a| a.strip_prefix("--user-data-dir=").map(str::to_string))
}

impl Platform for FakePlatform {
    fn os(&self) -> Os {
        Os::current()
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
        let exe = self
            .detect_claude()
            .map(|i| i.executable())
            .ok_or_else(|| Error::Launch("no install".into()))?;
        let dir = data_dir_arg(&cmd.args);
        let mut i = self.inner.lock().unwrap();
        i.spawned.push(cmd.clone());
        let running = i.procs.iter().any(|p| {
            p.exe.as_deref() == Some(exe.as_path())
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

    fn now(&self) -> u64 {
        self.inner.lock().unwrap().clock
    }

    fn sleep(&self, d: std::time::Duration) {
        self.advance(d.as_secs().max(1));
    }
}
