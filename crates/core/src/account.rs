//! Which account a data folder is signed into, read from the one non-secret
//! field Claude writes for it. Claude's `config.json` also holds token caches:
//! this module extracts `lastKnownAccountUuid` and drops everything else
//! immediately. Nothing else from that file is ever logged, returned or stored.

use std::path::Path;

const FILE: &str = "config.json";
const KEY: &str = "lastKnownAccountUuid";

pub fn account_id(data_dir: &Path) -> Option<String> {
    let bytes = std::fs::read(data_dir.join(FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    value
        .get(KEY)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_the_account_field() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(account_id(dir.path()), None);
        std::fs::write(
            dir.path().join(FILE),
            r#"{"lastKnownAccountUuid":"abc-123","oauth:tokenCache":"secret"}"#,
        )
        .unwrap();
        assert_eq!(account_id(dir.path()).as_deref(), Some("abc-123"));
    }

    #[test]
    fn tolerates_garbage() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "nope").unwrap();
        assert_eq!(account_id(dir.path()), None);
        std::fs::write(dir.path().join(FILE), r#"{"lastKnownAccountUuid":""}"#).unwrap();
        assert_eq!(account_id(dir.path()), None);
    }
}
