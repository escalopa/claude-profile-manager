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
pub const ENV_LAUNCHER_DIR: &str = "CPM_LAUNCHER_DIR";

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

    #[cfg(target_os = "macos")]
    fn clone_app(&self, src: &Path, dst: &Path) -> Result<()> {
        mac::clone_app(src, dst)
    }

    #[cfg(target_os = "macos")]
    fn set_file_icon(&self, path: &Path, png: &Path) -> Result<()> {
        mac::set_file_icon(path, png)
    }

    fn launcher_dir(&self) -> Option<PathBuf> {
        if let Some(dir) = env_path(ENV_LAUNCHER_DIR) {
            return Some(dir);
        }
        match Os::current() {
            Os::Macos => dirs::home_dir().map(|h| h.join("Applications")),
            // %APPDATA%\Microsoft\Windows\Start Menu\Programs
            Os::Windows => {
                dirs::data_dir().map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs"))
            }
            // $XDG_DATA_HOME/applications, normally ~/.local/share/applications.
            Os::Linux => dirs::data_dir().map(|d| d.join("applications")),
        }
    }

    fn self_exe(&self) -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        // Resolves symlinks such as a Homebrew `bin` link. Windows paths are already final.
        let exe = if cfg!(windows) {
            exe
        } else {
            std::fs::canonicalize(&exe).unwrap_or(exe)
        };
        // macOS runs apps opened straight from a download from a random read-only copy.
        // A launcher pointing there breaks on the next restart.
        (!exe.to_string_lossy().contains("/AppTranslocation/")).then_some(exe)
    }

    #[cfg(target_os = "macos")]
    fn activate(&self, pid: u32) -> Result<bool> {
        mac::activate(pid)
    }

    #[cfg(windows)]
    fn activate(&self, pid: u32) -> Result<bool> {
        Ok(win::activate(pid))
    }

    #[cfg(windows)]
    fn create_shortcut(
        &self,
        shortcut: &Path,
        target: &Path,
        args: &str,
        icon: &Path,
    ) -> Result<()> {
        shortcut::create(shortcut, target, args, icon)
    }

    #[cfg(windows)]
    fn tag_windows(&self, pid: u32, tag: &super::WindowTag) -> Result<()> {
        win::tag_windows(pid, tag)
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::Path;
    use std::process::{Command, Stdio};

    use crate::error::{Error, IoContext, Result};

    fn run(cmd: &mut Command, what: &str) -> Result<()> {
        let out = cmd
            .stdin(Stdio::null())
            .output()
            .map_err(|e| Error::Launch(format!("{what}: {e}")))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(Error::Launch(format!(
                "{what}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }

    /// `cp -c` makes an APFS clone: instant, and it shares disk blocks with the original.
    /// Built next to `dst` and swapped in, so a failed copy never leaves half an app.
    pub fn clone_app(src: &Path, dst: &Path) -> Result<()> {
        let parent = dst.parent().ok_or(Error::NoDir("app copy"))?;
        std::fs::create_dir_all(parent).at(parent)?;
        let tmp = parent.join(".copying.app");
        if tmp.exists() {
            std::fs::remove_dir_all(&tmp).at(&tmp)?;
        }
        run(
            Command::new("/bin/cp").arg("-cR").arg(src).arg(&tmp),
            "copying Claude (this needs an APFS disk)",
        )?;
        if dst.exists() {
            std::fs::remove_dir_all(dst).at(dst)?;
        }
        std::fs::rename(&tmp, dst).at(dst)
    }

    /// Unhides the process and brings all its windows to the front, through
    /// NSRunningApplication. Prints `true` when macOS accepted it.
    pub fn activate(pid: u32) -> Result<bool> {
        const SCRIPT: &str = "function run(a) { ObjC.import('AppKit'); \
            var app = $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(a[0])); \
            if (app.isNil()) { return false; } app.unhide; \
            return app.activateWithOptions($.NSApplicationActivateAllWindows); }";
        let out = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", SCRIPT])
            .arg(pid.to_string())
            .stdin(Stdio::null())
            .output()
            .map_err(|e| Error::Launch(format!("bringing Claude to the front: {e}")))?;
        Ok(out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true")
    }

    /// NSWorkspace.setIcon writes the icon into the bundle folder's `Icon\r` file, which
    /// the code signature doesn't cover. Run through JXA to keep AppKit out of this crate.
    pub fn set_file_icon(path: &Path, png: &Path) -> Result<()> {
        const SCRIPT: &str = "function run(a) { ObjC.import('AppKit'); \
            var img = $.NSImage.alloc.initWithContentsOfFile(a[1]); \
            if (img.isNil()) { throw new Error('unreadable icon'); } \
            if (!$.NSWorkspace.sharedWorkspace.setIconForFileOptions(img, a[0], 0)) { \
            throw new Error('setIcon failed'); } }";
        run(
            Command::new("/usr/bin/osascript")
                .args(["-l", "JavaScript", "-e", SCRIPT])
                .arg(path)
                .arg(png),
            "setting the Dock icon",
        )
    }
}

/// Windows Start menu shortcuts, written by the shell's own COM object through PowerShell so
/// no COM plumbing lives here. Values go in through environment variables, never quoted into
/// the script.
#[cfg(windows)]
mod shortcut {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};

    use crate::error::{Error, Result};

    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
        $s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:CPM_LNK); \
        $s.TargetPath = $env:CPM_TARGET; $s.Arguments = $env:CPM_ARGS; \
        $s.IconLocation = $env:CPM_ICON + ',0'; \
        $s.WorkingDirectory = [Environment]::GetFolderPath('UserProfile'); $s.Save()";

    pub fn create(lnk: &Path, target: &Path, args: &str, icon: &Path) -> Result<()> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("CPM_LNK", lnk)
            .env("CPM_TARGET", target)
            .env("CPM_ARGS", args)
            .env("CPM_ICON", icon)
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| Error::Launch(format!("powershell: {e}")))?;
        if out.status.success() && lnk.is_file() {
            Ok(())
        } else {
            Err(Error::Launch(format!(
                "creating the Start menu shortcut: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }
}

/// Windows taskbar: a window-level AppUserModelID puts the profile's windows in their own
/// taskbar group, and WM_SETICON gives them the coloured icon. Plain Win32 declarations,
/// like the rest of this file.
#[cfg(windows)]
mod win {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Mutex;

    use crate::error::{Error, Result};
    use crate::platform::WindowTag;

    type Hwnd = isize;

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);

    #[repr(C)]
    struct PropertyKey {
        fmtid: Guid,
        pid: u32,
    }

    /// PROPVARIANT: a type tag, padding, then a union of at most two pointers.
    #[repr(C)]
    struct PropVariant {
        vt: u16,
        reserved: [u16; 3],
        data: [usize; 2],
    }

    #[repr(C)]
    struct PropertyStoreVtbl {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_count: usize,
        get_at: usize,
        get_value: usize,
        set_value:
            unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> i32,
        commit: unsafe extern "system" fn(*mut c_void) -> i32,
    }

    const VT_BOOL: u16 = 11;
    const VT_LPWSTR: u16 = 31;
    // {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}: the System.AppUserModel.* properties.
    const APP_MODEL: Guid = Guid(
        0x9F4C_2855,
        0x9F79,
        0x4B39,
        [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
    );
    const PID_RELAUNCH_ICON: u32 = 3;
    const PID_RELAUNCH_NAME: u32 = 4;
    const PID_ID: u32 = 5;
    const PID_PREVENT_PINNING: u32 = 9;
    // {886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}
    const IID_PROPERTY_STORE: Guid = Guid(
        0x886D_8EEB,
        0x8CF2,
        0x4446,
        [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
    );
    const GW_OWNER: u32 = 4;
    const WM_SETICON: u32 = 0x0080;
    const IMAGE_ICON: u32 = 1;
    const LR_LOADFROMFILE: u32 = 0x10;
    const SMTO_ABORTIFHUNG: u32 = 2;
    const COINIT_APARTMENTTHREADED: u32 = 2;

    #[link(name = "user32")]
    extern "system" {
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn EnumWindows(cb: unsafe extern "system" fn(Hwnd, isize) -> i32, lp: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn GetWindow(hwnd: Hwnd, cmd: u32) -> Hwnd;
        fn LoadImageW(
            inst: isize,
            name: *const u16,
            kind: u32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> isize;
        fn SendMessageTimeoutW(
            hwnd: Hwnd,
            msg: u32,
            wp: usize,
            lp: isize,
            flags: u32,
            timeout: u32,
            result: *mut usize,
        ) -> isize;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetPropertyStoreForWindow(hwnd: Hwnd, riid: *const Guid, out: *mut *mut c_void)
            -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    }

    /// Windows already tagged, so polling doesn't redo the work every time.
    static DONE: Mutex<Option<HashSet<(Hwnd, String)>>> = Mutex::new(None);

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    unsafe extern "system" fn collect(hwnd: Hwnd, lp: isize) -> i32 {
        // SAFETY: `lp` is the `&mut (u32, Vec<Hwnd>)` passed by `windows_of`.
        let (pid, out) = &mut *(lp as *mut (u32, Vec<Hwnd>));
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == *pid && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER) == 0 {
            out.push(hwnd);
        }
        1
    }

    fn windows_of(pid: u32) -> Vec<Hwnd> {
        let mut found: (u32, Vec<Hwnd>) = (pid, Vec::new());
        // SAFETY: the callback only runs during this call and gets a pointer to `found`.
        unsafe { EnumWindows(collect, &mut found as *mut _ as isize) };
        found.1
    }

    /// Restores and brings forward the process's top-level windows. Windows may only flash
    /// the taskbar button when another app has the keyboard; that still counts as done.
    pub fn activate(pid: u32) -> bool {
        const SW_RESTORE: i32 = 9;
        let windows = windows_of(pid);
        for &hwnd in windows.iter().rev() {
            // SAFETY: Win32 calls on a window handle we just enumerated; one that closed in
            // between makes them fail harmlessly.
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
        }
        !windows.is_empty()
    }

    /// Sets string and bool properties on one window's property store.
    unsafe fn set_props(hwnd: Hwnd, tag: &WindowTag) -> Result<()> {
        let mut store: *mut c_void = std::ptr::null_mut();
        let hr = SHGetPropertyStoreForWindow(hwnd, &IID_PROPERTY_STORE, &mut store);
        if hr < 0 || store.is_null() {
            return Err(Error::Launch(format!("window properties: 0x{hr:08x}")));
        }
        let vtbl = &**(store as *mut *const PropertyStoreVtbl);
        let icon = wide(tag.icon.as_os_str());
        let name = wide(tag.name.as_ref());
        let id = wide(tag.app_id.as_ref());
        let text = |s: &Vec<u16>| PropVariant {
            vt: VT_LPWSTR,
            reserved: [0; 3],
            data: [s.as_ptr() as usize, 0],
        };
        let key = |pid| PropertyKey {
            fmtid: Guid(APP_MODEL.0, APP_MODEL.1, APP_MODEL.2, APP_MODEL.3),
            pid,
        };
        // A pin would start Claude without the profile, so pinning is turned off.
        let no_pin = PropVariant {
            vt: VT_BOOL,
            reserved: [0; 3],
            data: [0xFFFF, 0],
        };
        // The ID goes last: the taskbar regroups the window when it changes.
        for (pid, value) in [
            (PID_RELAUNCH_ICON, text(&icon)),
            (PID_RELAUNCH_NAME, text(&name)),
            (PID_PREVENT_PINNING, no_pin),
            (PID_ID, text(&id)),
        ] {
            (vtbl.set_value)(store, &key(pid), &value);
        }
        (vtbl.commit)(store);
        (vtbl.release)(store);
        Ok(())
    }

    pub fn tag_windows(pid: u32, tag: &WindowTag) -> Result<()> {
        let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
        let done = done.get_or_insert_with(HashSet::new);
        let path = wide(tag.icon.as_os_str());
        for hwnd in windows_of(pid) {
            if done.contains(&(hwnd, tag.app_id.clone())) {
                continue;
            }
            // SAFETY: Win32 calls on a window handle we just enumerated; a window that closed
            // in between makes them fail harmlessly. Icons are kept for the process lifetime.
            unsafe {
                CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED);
                set_props(hwnd, tag)?;
                for (which, size) in [(0usize, 16), (1usize, 32)] {
                    let icon =
                        LoadImageW(0, path.as_ptr(), IMAGE_ICON, size, size, LR_LOADFROMFILE);
                    if icon != 0 {
                        let mut r = 0usize;
                        SendMessageTimeoutW(
                            hwnd,
                            WM_SETICON,
                            which,
                            icon,
                            SMTO_ABORTIFHUNG,
                            500,
                            &mut r,
                        );
                    }
                }
            }
            done.insert((hwnd, tag.app_id.clone()));
        }
        Ok(())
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
