//! Health checks for `cpm doctor` and the UI's diagnostics panel.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::error::Result;
use crate::manager::{Confidence, Manager};
use crate::platform::{InstallKind, Platform};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub level: Level,
    pub title: String,
    pub detail: String,
}

fn check(level: Level, title: impl Into<String>, detail: impl Into<String>) -> Check {
    Check {
        level,
        title: title.into(),
        detail: detail.into(),
    }
}

pub fn run<P: Platform>(m: &Manager<P>) -> Result<Vec<Check>> {
    let mut out = Vec::new();

    match m.install() {
        Some(i) if i.executable().exists() => out.push(check(
            Level::Ok,
            "Claude Desktop found",
            format!("{:?} at {}", i.kind, i.path.display()),
        )),
        Some(i) => out.push(check(
            Level::Fail,
            "Claude Desktop path is wrong",
            format!(
                "{} does not exist; fix it with `cpm config set claude-path <path>`",
                i.executable().display()
            ),
        )),
        None => out.push(check(
            Level::Fail,
            "Claude Desktop not found",
            "Install Claude Desktop, or set its path with `cpm config set claude-path <path>`",
        )),
    }

    if m.install()
        .is_some_and(|i| i.kind == InstallKind::WindowsMsix)
    {
        out.push(check(
            Level::Warn,
            "Microsoft Store install",
            "Store apps may redirect %APPDATA% writes into their package folder. If a profile loses its sign-in after restart, compare %APPDATA%\\Claude-<id> with %LOCALAPPDATA%\\Packages\\Claude_*\\LocalCache\\Roaming\\Claude-<id>.",
        ));
    }

    let views = m.list()?;
    for v in views.iter().skip(1) {
        if !v.data_dir.exists() {
            out.push(check(
                Level::Warn,
                format!("Profile '{}' has no data folder", v.target.display_name()),
                format!(
                    "{} is missing; it will be created empty on next launch (signed out)",
                    v.data_dir.display()
                ),
            ));
        }
    }

    // Two profiles on one account usually means a sign-in link landed in the wrong window.
    let mut by_account: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for v in &views {
        if let Some(a) = &v.account_id {
            by_account
                .entry(a.as_str())
                .or_default()
                .push(v.target.display_name());
        }
    }
    let dupes: Vec<_> = by_account.values().filter(|n| n.len() > 1).collect();
    if dupes.is_empty() {
        out.push(check(
            Level::Ok,
            "Accounts are distinct",
            "No two profiles report the same account",
        ));
    } else {
        for names in dupes {
            out.push(check(
                Level::Warn,
                "Profiles share one account",
                format!(
                    "{} are signed into the same account. Sign out in the wrong one, then run `cpm login <profile>`.",
                    names.join(", ")
                ),
            ));
        }
    }

    let status = m.status()?;
    for s in &status.suspects {
        let how = match s.confidence {
            Confidence::Certain => "was relaunched by an update",
            Confidence::Possible => "may have been relaunched by an update",
        };
        out.push(check(
            Level::Warn,
            format!("Profile '{}' {how}", s.slug),
            format!(
                "It is now running as the default profile (pid {}). Run `cpm fix` to restore it.",
                s.default_pid
            ),
        ));
    }

    Ok(out)
}
