//! The only place where operating systems differ. Everything above this layer
//! is plain logic that runs (and is tested) identically on every OS.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::error::Result;
use crate::paths;

#[cfg(any(test, feature = "testing"))]
pub mod fake;
pub mod system;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Macos,
    Windows,
    Linux,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::Macos
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// How Claude Desktop is installed; decides how it is launched and how its
/// processes are recognised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    /// `Claude.app`; `path` is the bundle.
    MacBundle,
    /// Squirrel installer; `path` is `%LOCALAPPDATA%\AnthropicClaude\claude.exe`.
    WindowsSquirrel,
    /// Microsoft Store / MSIX; `path` is the app execution alias.
    WindowsMsix,
    /// Official Linux package; `path` is the launcher on PATH.
    Linux,
    /// An executable chosen by the user (or a test double). Matched exactly.
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClaudeInstall {
    pub kind: InstallKind,
    pub path: PathBuf,
}

/// Linux install roots where the real Electron binary may live when the
/// launcher on PATH is a wrapper script.
const LINUX_ROOTS: &[&str] = &[
    "/usr/lib/claude-desktop",
    "/usr/share/claude-desktop",
    "/opt/claude-desktop",
    "/opt/Claude",
];

impl ClaudeInstall {
    /// Builds an install from a user-supplied path.
    pub fn custom(path: PathBuf) -> Self {
        let kind = if path.extension().is_some_and(|e| e == "app") {
            InstallKind::MacBundle
        } else {
            InstallKind::Custom
        };
        Self { kind, path }
    }

    /// The main executable.
    pub fn executable(&self) -> PathBuf {
        match self.kind {
            InstallKind::MacBundle => self.path.join("Contents/MacOS/Claude"),
            _ => self.path.clone(),
        }
    }

    /// True if `exe` is this install's main Claude executable. Deliberately
    /// strict: Claude Code's CLI is also called `claude`, and treating it as
    /// Claude Desktop would let `login` quit the user's terminal sessions.
    pub fn owns_executable(&self, exe: &Path) -> bool {
        // Split on both separators so Windows paths are understood on any host.
        let full = exe.to_string_lossy().to_lowercase();
        let file = full
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_string();
        match self.kind {
            InstallKind::MacBundle => paths::same(exe, &self.executable()),
            InstallKind::WindowsSquirrel => {
                file == "claude.exe"
                    && self
                        .path
                        .parent()
                        .is_some_and(|root| paths::is_within(exe, root))
            }
            InstallKind::WindowsMsix => {
                let lower = exe.to_string_lossy().to_lowercase();
                file == "claude.exe"
                    && (lower.contains("\\windowsapps\\claude")
                        || lower.contains("\\windowsapps\\anthropic"))
            }
            InstallKind::Linux => {
                paths::same(exe, &self.path)
                    || LINUX_ROOTS
                        .iter()
                        .any(|r| paths::is_within(exe, Path::new(r)) && !file.contains("sandbox"))
            }
            InstallKind::Custom => paths::same(exe, &self.path),
        }
    }
}

/// A process to start. Built by [`crate::launch`], run by [`Platform::spawn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(String, OsString)>,
    /// Wait for the program to exit and check its status (`open` on macOS
    /// exits right after handing off to launchd). Otherwise detach.
    pub wait: bool,
}

/// A running process, as much as the OS tells us about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcInfo {
    pub pid: u32,
    pub exe: Option<PathBuf>,
    pub args: Vec<String>,
    /// Unix seconds.
    pub started_at: u64,
}

/// What makes a profile's Windows taskbar button its own: a separate group and icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowTag {
    /// AppUserModelID, e.g. `cpm.work`.
    pub app_id: String,
    /// A `.ico` file.
    pub icon: PathBuf,
    pub name: String,
}

pub trait Platform: Send + Sync {
    fn os(&self) -> Os;
    /// Parent of Claude's data folder (`~/Library/Application Support`, `%APPDATA%`, `~/.config`).
    fn app_data_dir(&self) -> Result<PathBuf>;
    /// Where this tool keeps its registry, state and per-profile Claude Code dirs.
    fn cpm_data_dir(&self) -> Result<PathBuf>;
    fn detect_claude(&self) -> Option<ClaudeInstall>;
    fn spawn(&self, cmd: &LaunchCommand) -> Result<()>;
    /// Processes of the current user.
    fn processes(&self) -> Vec<ProcInfo>;
    /// Asks a process to quit gracefully (never a hard kill).
    fn quit(&self, pid: u32) -> Result<()>;
    /// Moves a file or directory to the OS trash.
    fn trash(&self, path: &Path) -> Result<()>;

    /// Replaces `dst` with a copy-on-write clone of the bundle `src` (macOS, APFS).
    fn clone_app(&self, _src: &Path, _dst: &Path) -> Result<()> {
        Err(crate::error::Error::Unsupported(
            "copying Claude for a coloured Dock icon",
        ))
    }

    /// Gives a file or bundle a Finder custom icon from a PNG file (macOS). The icon is
    /// stored next to the bundle's contents, outside its code signature.
    fn set_file_icon(&self, _path: &Path, _png: &Path) -> Result<()> {
        Err(crate::error::Error::Unsupported("custom file icons"))
    }

    /// Where per-user app launchers go: `~/Applications` on macOS, the Start menu's
    /// `Programs` folder on Windows, `~/.local/share/applications` on Linux.
    fn launcher_dir(&self) -> Option<PathBuf> {
        None
    }

    /// This program, which launchers run as `<program> launch <slug>`. `None` when it can't
    /// be found or sits somewhere temporary.
    fn self_exe(&self) -> Option<PathBuf> {
        None
    }

    /// Writes a Windows shortcut (`.lnk`) that runs `target` with `args`.
    fn create_shortcut(
        &self,
        _shortcut: &Path,
        _target: &Path,
        _args: &str,
        _icon: &Path,
    ) -> Result<()> {
        Err(crate::error::Error::Unsupported("Start menu shortcuts"))
    }

    /// Brings a running Claude's windows to the front. `Ok(false)` when this OS can't, or
    /// didn't: the caller then falls back to launching it again.
    fn activate(&self, _pid: u32) -> Result<bool> {
        Ok(false)
    }

    /// Gives the windows of a process their own taskbar group and icon (Windows).
    fn tag_windows(&self, _pid: u32, _tag: &WindowTag) -> Result<()> {
        Ok(())
    }

    fn now(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d)
    }
}
