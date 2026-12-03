//! Builds the command that starts Claude for a profile. Pure: no I/O, so
//! the exact argv/env for every install kind is unit-tested on any OS.

use std::ffi::OsString;
use std::path::Path;

use crate::platform::{ClaudeInstall, InstallKind, LaunchCommand};

pub const DATA_DIR_FLAG: &str = "--user-data-dir";
pub const CODE_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";

/// `data_dir`/`code_dir` are `None` for the default profile.
pub fn build(
    install: &ClaudeInstall,
    data_dir: Option<&Path>,
    code_dir: Option<&Path>,
) -> LaunchCommand {
    let data_arg = data_dir.map(|d| {
        let mut a = OsString::from(format!("{DATA_DIR_FLAG}="));
        a.push(d.as_os_str());
        a
    });
    let env: Vec<(String, OsString)> = code_dir
        .map(|c| (CODE_DIR_ENV.to_string(), c.as_os_str().to_owned()))
        .into_iter()
        .collect();

    match install.kind {
        // `open -n` makes launchd the parent: Claude gets its own Dock icon and
        // its own permission prompts, and survives the terminal closing.
        // `--env` is the only way to pass env through `open`.
        InstallKind::MacBundle => {
            let mut args: Vec<OsString> =
                vec!["-n".into(), "-a".into(), install.path.clone().into()];
            for (k, v) in &env {
                let mut kv = OsString::from(format!("{k}="));
                kv.push(v);
                args.push("--env".into());
                args.push(kv);
            }
            if let Some(a) = data_arg {
                args.push("--args".into());
                args.push(a);
            }
            LaunchCommand {
                program: "/usr/bin/open".into(),
                args,
                env: Vec::new(),
                wait: true,
            }
        }
        _ => LaunchCommand {
            program: install.executable(),
            args: data_arg.into_iter().collect(),
            env,
            wait: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn s(v: &[OsString]) -> Vec<String> {
        v.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn mac_profile_uses_open_with_env_and_flag() {
        let i = ClaudeInstall {
            kind: InstallKind::MacBundle,
            path: "/Applications/Claude.app".into(),
        };
        let c = build(
            &i,
            Some(Path::new("/d/Claude-work")),
            Some(Path::new("/c/work")),
        );
        assert_eq!(c.program, PathBuf::from("/usr/bin/open"));
        assert!(c.wait);
        assert!(c.env.is_empty());
        assert_eq!(
            s(&c.args),
            [
                "-n",
                "-a",
                "/Applications/Claude.app",
                "--env",
                "CLAUDE_CONFIG_DIR=/c/work",
                "--args",
                "--user-data-dir=/d/Claude-work"
            ]
        );
    }

    #[test]
    fn mac_default_has_no_flags() {
        let i = ClaudeInstall {
            kind: InstallKind::MacBundle,
            path: "/Applications/Claude.app".into(),
        };
        let c = build(&i, None, None);
        assert_eq!(s(&c.args), ["-n", "-a", "/Applications/Claude.app"]);
    }

    #[test]
    fn direct_exec_kinds() {
        for kind in [
            InstallKind::WindowsSquirrel,
            InstallKind::WindowsMsix,
            InstallKind::Linux,
            InstallKind::Custom,
        ] {
            let i = ClaudeInstall {
                kind,
                path: "/x/claude".into(),
            };
            let c = build(&i, Some(Path::new("/d/Claude-w")), Some(Path::new("/c/w")));
            assert_eq!(c.program, PathBuf::from("/x/claude"));
            assert!(!c.wait);
            assert_eq!(s(&c.args), ["--user-data-dir=/d/Claude-w"]);
            assert_eq!(
                c.env,
                [("CLAUDE_CONFIG_DIR".to_string(), OsString::from("/c/w"))]
            );
        }
    }

    #[test]
    fn paths_with_spaces_stay_one_argument() {
        let i = ClaudeInstall {
            kind: InstallKind::Custom,
            path: "/x/claude".into(),
        };
        let c = build(&i, Some(Path::new("/Application Support/Claude-w")), None);
        assert_eq!(
            s(&c.args),
            ["--user-data-dir=/Application Support/Claude-w"]
        );
    }
}
