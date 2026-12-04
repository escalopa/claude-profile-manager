//! Recognises Claude Desktop main processes and which data dir each uses.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::launch::DATA_DIR_FLAG;
#[cfg(test)]
use crate::platform::ClaudeInstall;
use crate::platform::ProcInfo;

/// Present in argv when Claude relaunches itself after installing an update.
pub const REOPENED_AFTER_UPDATE: &str = "--reopened-after-update";

/// Who a running Claude instance belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Owner {
    Default,
    Profile(String),
    /// A `--user-data-dir` that no profile owns (another tool, a manual launch).
    Unmanaged(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Instance {
    pub owner: Owner,
    pub pid: u32,
    /// Unix seconds.
    pub started_at: u64,
    pub reopened_after_update: bool,
    /// The profile whose coloured copy of Claude this runs from (macOS Dock icons), even
    /// when it lost its `--user-data-dir` in an update relaunch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// The value of `--user-data-dir`, in either `--flag=value` or `--flag value` form.
pub fn data_dir_arg(args: &[String]) -> Option<PathBuf> {
    let eq = format!("{DATA_DIR_FLAG}=");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(v) = a.strip_prefix(&eq) {
            return Some(PathBuf::from(v.trim_matches('"')));
        }
        if a == DATA_DIR_FLAG {
            return it.next().map(PathBuf::from);
        }
    }
    None
}

/// Electron helpers (renderer, GPU, utility…) carry `--type=`; the main process does not.
pub fn is_helper(args: &[String]) -> bool {
    args.iter().any(|a| a.starts_with("--type="))
}

/// Claude main processes (executables accepted by `owns`), with their data dir
/// (None = default).
pub fn claude_mains<'a>(
    procs: &'a [ProcInfo],
    owns: impl Fn(&Path) -> bool + 'a,
) -> impl Iterator<Item = (&'a ProcInfo, Option<PathBuf>)> + 'a {
    procs
        .iter()
        .filter(|p| !is_helper(&p.args))
        .filter(move |p| p.exe.as_deref().is_some_and(&owns))
        .map(|p| (p, data_dir_arg(&p.args)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::InstallKind;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_both_flag_forms() {
        assert_eq!(
            data_dir_arg(&v(&["x", "--user-data-dir=/a b"])),
            Some("/a b".into())
        );
        assert_eq!(
            data_dir_arg(&v(&["x", "--user-data-dir", "/c"])),
            Some("/c".into())
        );
        assert_eq!(
            data_dir_arg(&v(&["x", "--user-data-dir=\"/q\""])),
            Some("/q".into())
        );
        assert_eq!(data_dir_arg(&v(&["x", "--other"])), None);
    }

    #[test]
    fn filters_helpers_and_foreign_binaries() {
        let install = ClaudeInstall {
            kind: InstallKind::Custom,
            path: "/apps/claude".into(),
        };
        let p = |pid, exe: &str, args: &[&str]| ProcInfo {
            pid,
            exe: Some(exe.into()),
            args: v(args),
            started_at: 0,
        };
        let procs = vec![
            p(1, "/apps/claude", &["claude"]),
            p(
                2,
                "/apps/claude",
                &["claude", "--type=renderer", "--user-data-dir=/d"],
            ),
            p(3, "/apps/claude", &["claude", "--user-data-dir=/d"]),
            // Claude Code CLI: same file name, different binary. Must be ignored.
            p(4, "/home/u/.local/bin/claude", &["claude"]),
        ];
        let got: Vec<_> = claude_mains(&procs, |e| install.owns_executable(e))
            .map(|(p, d)| (p.pid, d))
            .collect();
        assert_eq!(got, vec![(1, None), (3, Some("/d".into()))]);
    }

    #[test]
    fn mac_bundle_matches_only_main_executable() {
        let install = ClaudeInstall {
            kind: InstallKind::MacBundle,
            path: "/Applications/Claude.app".into(),
        };
        assert!(install.owns_executable("/Applications/Claude.app/Contents/MacOS/Claude".as_ref()));
        assert!(!install.owns_executable(
            "/Applications/Claude.app/Contents/Frameworks/Claude Helper.app/Contents/MacOS/Claude Helper".as_ref()
        ));
        assert!(!install.owns_executable("/opt/homebrew/bin/claude".as_ref()));
    }

    #[test]
    fn windows_kinds() {
        let sq = ClaudeInstall {
            kind: InstallKind::WindowsSquirrel,
            path: "/u/AppData/Local/AnthropicClaude/claude.exe".into(),
        };
        assert!(
            sq.owns_executable("/u/AppData/Local/AnthropicClaude/app-1.2.3/claude.exe".as_ref())
        );
        assert!(!sq.owns_executable("/u/.local/bin/claude.exe".as_ref()));
        let msix = ClaudeInstall {
            kind: InstallKind::WindowsMsix,
            path: "C:\\x".into(),
        };
        assert!(msix.owns_executable(
            "C:\\Program Files\\WindowsApps\\Claude_1.0.0.0_x64__abc\\app\\claude.exe".as_ref()
        ));
        assert!(!msix.owns_executable("C:\\Users\\u\\.local\\bin\\claude.exe".as_ref()));
    }
}
