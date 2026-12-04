//! The real platform: paths, Claude detection, process control and trash for
//! the OS this binary was built for.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use super::{ClaudeInstall, InstallKind, LaunchCommand, Os, Platform, ProcInfo};
use crate::error::{Error, Result};

/// Env var overrides, mainly for tests and portable setups.
pub const ENV_HOME: &str = "CPM_HOME";
pub const ENV_APP_DATA: &str = "CPM_APP_DATA_DIR";

#[derive(Debug, Default)]
pub struct SystemPlatform;

impl SystemPlatform {
    pub fn new() -> Self {
        Self
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Platform for SystemPlatform {
    fn os(&self) -> Os {
        Os::current()
    }

    fn app_data_dir(&self) -> Result<PathBuf> {
        // macOS: ~/Library/Application Support · Windows: %APPDATA% · Linux: $XDG_CONFIG_HOME
        env_path(ENV_APP_DATA)
            .or_else(dirs::config_dir)
            .ok_or(Error::NoDir("application data"))
    }

    fn cpm_data_dir(&self) -> Result<PathBuf> {
        env_path(ENV_HOME)
            .or_else(|| dirs::config_dir().map(|d| d.join("claude-profile-manager")))
            .ok_or(Error::NoDir("configuration"))
    }

    fn detect_claude(&self) -> Option<ClaudeInstall> {
        detect()
    }

    fn spawn(&self, cmd: &LaunchCommand) -> Result<()> {
        let mut c = Command::new(&cmd.program);
        c.args(&cmd.args)
            .envs(cmd.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null());
        if cmd.wait {
            let out = c
                .output()
                .map_err(|e| Error::Launch(format!("{}: {e}", cmd.program.display())))?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                return Err(Error::Launch(format!(
                    "{} exited with {}: {}",
                    cmd.program.display(),
                    out.status,
                    stderr.trim()
                )));
            }
            return Ok(());
        }
        c.stdout(Stdio::null()).stderr(Stdio::null());
        detach(&mut c);
        let mut child = c
            .spawn()
            .map_err(|e| Error::Launch(format!("{}: {e}", cmd.program.display())))?;
        // Reap the child when it exits so a long-running UI never collects zombies.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    fn processes(&self) -> Vec<ProcInfo> {
        let mut sys = System::new();
        let kind = ProcessRefreshKind::nothing()
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always)
            .with_user(UpdateKind::Always);
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let me = sysinfo::get_current_pid()
            .ok()
            .and_then(|pid| sys.process(pid))
            .and_then(|p| p.user_id().cloned());
        sys.processes()
            .values()
            .filter(|p| me.is_none() || p.user_id() == me.as_ref())
            .map(|p| ProcInfo {
                pid: p.pid().as_u32(),
                exe: p.exe().map(Path::to_path_buf),
                args: p
                    .cmd()
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect(),
                started_at: p.start_time(),
            })
            .collect()
    }

    fn quit(&self, pid: u32) -> Result<()> {
        quit(pid)
    }

    fn trash(&self, path: &Path) -> Result<()> {
        trash::delete(path).map_err(|e| Error::Trash {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })
    }
}

#[cfg(unix)]
fn detach(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    // New process group: closing the terminal must not take Claude down.
    c.process_group(0);
}

#[cfg(windows)]
fn detach(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    c.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    stop_inheriting_own_stdio();
}

/// Windows passes every inheritable handle of ours to the child, not just the
/// ones set on the `Command`. Our own stdin/stdout/stderr are inheritable when
/// they came from a pipe (a script, a test harness), so Claude would keep that
/// pipe open and whoever reads our output would hang until Claude quits.
/// The child gets null stdio explicitly, so it never needs ours.
#[cfg(windows)]
fn stop_inheriting_own_stdio() {
    use std::ffi::c_void;
    const STD_HANDLES: [u32; 3] = [-10i32 as u32, -11i32 as u32, -12i32 as u32];
    const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
    }
    for which in STD_HANDLES {
        // SAFETY: plain Win32 calls on our own process's standard handles; an
        // invalid or missing handle just makes SetHandleInformation fail.
        unsafe {
            let h = GetStdHandle(which);
            if !h.is_null() && h as isize != -1 {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

#[cfg(unix)]
fn quit(pid: u32) -> Result<()> {
    // SIGTERM: Electron runs its normal quit path (saves state, closes windows).
    let status = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .map_err(|e| Error::Launch(format!("kill: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Launch(format!("could not signal pid {pid}")))
    }
}

#[cfg(windows)]
fn quit(pid: u32) -> Result<()> {
    // Without /F, taskkill asks the app to close (WM_CLOSE) instead of killing it.
    let status = Command::new("taskkill")
        .args(["/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| Error::Launch(format!("taskkill: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Launch(format!("could not ask pid {pid} to close")))
    }
}

fn first_existing(
    candidates: impl IntoIterator<Item = (InstallKind, PathBuf)>,
) -> Option<ClaudeInstall> {
    candidates
        .into_iter()
        .find(|(_, p)| p.exists())
        .map(|(kind, path)| ClaudeInstall { kind, path })
}

#[cfg(target_os = "macos")]
fn detect() -> Option<ClaudeInstall> {
    let mut c = vec![(
        InstallKind::MacBundle,
        PathBuf::from("/Applications/Claude.app"),
    )];
    if let Some(home) = dirs::home_dir() {
        c.push((InstallKind::MacBundle, home.join("Applications/Claude.app")));
    }
    first_existing(c)
}

#[cfg(windows)]
fn detect() -> Option<ClaudeInstall> {
    let local = env_path("LOCALAPPDATA").or_else(dirs::data_local_dir)?;
    let apps = local.join("Microsoft").join("WindowsApps");
    first_existing([
        (
            InstallKind::WindowsSquirrel,
            local.join("AnthropicClaude").join("claude.exe"),
        ),
        (InstallKind::WindowsMsix, apps.join("claude.exe")),
        (InstallKind::WindowsMsix, apps.join("Claude.exe")),
        (InstallKind::WindowsMsix, apps.join("claude-desktop.exe")),
    ])
}

#[cfg(all(unix, not(target_os = "macos")))]
fn detect() -> Option<ClaudeInstall> {
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|d| d.join("claude-desktop"))
            .find(|p| p.is_file())
    });
    first_existing(
        on_path
            .into_iter()
            .chain([
                PathBuf::from("/usr/bin/claude-desktop"),
                PathBuf::from("/opt/Claude/claude-desktop"),
                PathBuf::from("/opt/claude-desktop/claude-desktop"),
            ])
            .map(|p| (InstallKind::Linux, p)),
    )
}
