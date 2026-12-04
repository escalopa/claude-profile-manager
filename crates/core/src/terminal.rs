//! Terminal integration: make the `claude` CLI (and anything else run from a
//! shell) use the same Claude Code account as a profile, by setting
//! `CLAUDE_CONFIG_DIR` the same way the profile's desktop app gets it.
//!
//! Rendering is pure so every shell's quoting is unit-tested on any OS.

use std::ffi::{OsStr, OsString};
use std::process::Command;
use std::str::FromStr;

use crate::error::{Error, Result};
use crate::launch::CODE_DIR_ENV;

/// Set for every profile terminal, so prompts and scripts can tell which profile is active.
pub const PROFILE_ENV: &str = "CPM_PROFILE";

/// Environment changes that point a terminal at one profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalEnv {
    /// The profile's id (`default` for the normal install).
    pub slug: String,
    pub set: Vec<(String, OsString)>,
    pub unset: Vec<String>,
}

impl TerminalEnv {
    /// For a profile with its own Claude Code dir, or the default profile (`code_dir = None`),
    /// which uses `~/.claude` and so must not inherit another profile's `CLAUDE_CONFIG_DIR`.
    pub fn new(slug: &str, code_dir: Option<&OsStr>) -> Self {
        let mut set = vec![(PROFILE_ENV.to_string(), OsString::from(slug))];
        let mut unset = Vec::new();
        match code_dir {
            Some(dir) => set.push((CODE_DIR_ENV.to_string(), dir.to_owned())),
            None => unset.push(CODE_DIR_ENV.to_string()),
        }
        TerminalEnv {
            slug: slug.to_string(),
            set,
            unset,
        }
    }

    /// Applies the changes to a command about to be spawned.
    pub fn apply(&self, cmd: &mut Command) {
        for k in &self.unset {
            cmd.env_remove(k);
        }
        for (k, v) in &self.set {
            cmd.env(k, v);
        }
    }

    /// Shell code that applies the changes, for `eval "$(cpm env work)"` and the like.
    pub fn render(&self, shell: Shell) -> String {
        let mut out = String::new();
        for k in &self.unset {
            out.push_str(&match shell {
                Shell::Posix => format!("unset {k}\n"),
                Shell::Fish => format!("set -e {k}\n"),
                Shell::PowerShell => format!("Remove-Item Env:{k} -ErrorAction SilentlyContinue\n"),
                Shell::Cmd => format!("set {k}=\n"),
            });
        }
        for (k, v) in &self.set {
            let v = v.to_string_lossy();
            out.push_str(&match shell {
                Shell::Posix => format!("export {k}={}\n", posix_quote(&v)),
                Shell::Fish => format!("set -gx {k} {}\n", fish_quote(&v)),
                Shell::PowerShell => format!("$env:{k} = '{}'\n", v.replace('\'', "''")),
                // cmd has no quoting for `set`; the quotes form part of the syntax
                // `set "K=V"` so spaces and most specials are kept as is.
                Shell::Cmd => format!("set \"{k}={v}\"\n"),
            });
        }
        out
    }
}

/// Which syntax to print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// sh, bash, zsh and other POSIX shells.
    Posix,
    Fish,
    PowerShell,
    Cmd,
}

impl Shell {
    /// Guesses the user's shell from the program a shell would run (`$SHELL`), falling back
    /// to the OS default.
    pub fn detect(shell_path: Option<&OsStr>) -> Shell {
        if let Some(p) = shell_path {
            // Split on both separators, so a Windows path is understood on any OS.
            let p = p.to_string_lossy();
            let file = p
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_lowercase();
            let name = file.strip_suffix(".exe").unwrap_or(&file);
            if let Ok(s) = name.parse() {
                return s;
            }
        }
        if cfg!(windows) {
            Shell::PowerShell
        } else {
            Shell::Posix
        }
    }
}

impl FromStr for Shell {
    type Err = Error;
    fn from_str(s: &str) -> Result<Shell> {
        Ok(match s.to_lowercase().as_str() {
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "posix" => Shell::Posix,
            "fish" => Shell::Fish,
            "powershell" | "pwsh" => Shell::PowerShell,
            "cmd" => Shell::Cmd,
            _ => {
                return Err(Error::InvalidConfigValue {
                    key: "shell".into(),
                    value: s.into(),
                    expected: "bash, zsh, fish, powershell or cmd",
                })
            }
        })
    }
}

/// The interactive shell to open for `cpm shell`: `$SHELL`, or the OS default.
pub fn interactive_shell(shell_env: Option<OsString>) -> OsString {
    match shell_env {
        Some(s) if !s.is_empty() => s,
        _ if cfg!(windows) => "powershell.exe".into(),
        _ => "/bin/sh".into(),
    }
}

/// Runs `program args…` with the profile's environment, attached to this terminal, and
/// returns its exit code (1 if it was killed by a signal).
pub fn run(env: &TerminalEnv, program: &OsStr, args: &[OsString]) -> Result<i32> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    env.apply(&mut cmd);
    let status = cmd.status().map_err(|e| Error::Io {
        path: program.into(),
        source: e,
    })?;
    Ok(status.code().unwrap_or(1))
}

fn posix_quote(v: &str) -> String {
    format!("'{}'", v.replace('\'', r"'\''"))
}

fn fish_quote(v: &str) -> String {
    format!("'{}'", v.replace('\\', r"\\").replace('\'', r"\'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> TerminalEnv {
        TerminalEnv::new("work", Some(OsStr::new("/home/me/it's here/claude-code")))
    }

    #[test]
    fn renders_each_shell_with_safe_quoting() {
        assert_eq!(
            work().render(Shell::Posix),
            "export CPM_PROFILE='work'\nexport CLAUDE_CONFIG_DIR='/home/me/it'\\''s here/claude-code'\n"
        );
        assert_eq!(
            work().render(Shell::Fish),
            "set -gx CPM_PROFILE 'work'\nset -gx CLAUDE_CONFIG_DIR '/home/me/it\\'s here/claude-code'\n"
        );
        assert_eq!(
            work().render(Shell::PowerShell),
            "$env:CPM_PROFILE = 'work'\n$env:CLAUDE_CONFIG_DIR = '/home/me/it''s here/claude-code'\n"
        );
        assert_eq!(
            work().render(Shell::Cmd),
            "set \"CPM_PROFILE=work\"\nset \"CLAUDE_CONFIG_DIR=/home/me/it's here/claude-code\"\n"
        );
    }

    #[test]
    fn default_profile_clears_the_override() {
        let d = TerminalEnv::new("default", None);
        assert_eq!(d.unset, vec!["CLAUDE_CONFIG_DIR"]);
        assert_eq!(
            d.render(Shell::Posix),
            "unset CLAUDE_CONFIG_DIR\nexport CPM_PROFILE='default'\n"
        );
        assert!(d
            .render(Shell::Fish)
            .starts_with("set -e CLAUDE_CONFIG_DIR\n"));
    }

    #[test]
    fn detects_shells() {
        assert_eq!(Shell::detect(Some(OsStr::new("/bin/zsh"))), Shell::Posix);
        assert_eq!(
            Shell::detect(Some(OsStr::new("/opt/homebrew/bin/fish"))),
            Shell::Fish
        );
        assert_eq!(
            Shell::detect(Some(OsStr::new(r"C:\x\pwsh.exe"))),
            Shell::PowerShell
        );
        assert_eq!("PowerShell".parse::<Shell>().unwrap(), Shell::PowerShell);
        assert!("tcsh".parse::<Shell>().is_err());
    }

    #[test]
    fn apply_sets_and_removes() {
        let mut cmd = Command::new("x");
        TerminalEnv::new("default", None).apply(&mut cmd);
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(envs.contains(&(OsStr::new(CODE_DIR_ENV), None)));
        assert!(envs.contains(&(OsStr::new(PROFILE_ENV), Some(OsStr::new("default")))));
    }

    #[cfg(unix)]
    #[test]
    fn run_passes_the_environment_and_exit_code() {
        let env = TerminalEnv::new("work", Some(OsStr::new("/p/claude-code")));
        let check =
            r#"[ "$CLAUDE_CONFIG_DIR" = /p/claude-code ] && [ "$CPM_PROFILE" = work ] && exit 7"#;
        let code = run(&env, OsStr::new("sh"), &["-c".into(), check.into()]).unwrap();
        assert_eq!(code, 7);
    }
}
