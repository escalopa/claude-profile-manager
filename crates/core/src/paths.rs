//! Path comparison that survives symlinks (`/var` → `/private/var` on macOS)
//! and case-insensitive file systems (Windows).

use std::path::{Path, PathBuf};

pub fn normalize(p: &Path) -> PathBuf {
    let p = dunce_canonicalize(p);
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p
    }
}

/// Canonicalizes when the path exists; otherwise canonicalizes the closest
/// existing ancestor and re-appends the rest, so not-yet-created profile dirs
/// still compare equal to what a running process reports.
fn dunce_canonicalize(p: &Path) -> PathBuf {
    if let Ok(c) = p.canonicalize() {
        return strip_verbatim(c);
    }
    let mut tail = Vec::new();
    let mut cur = p;
    while let Some(parent) = cur.parent() {
        if let Some(name) = cur.file_name() {
            tail.push(name.to_owned());
        }
        if let Ok(c) = parent.canonicalize() {
            let mut out = strip_verbatim(c);
            for t in tail.iter().rev() {
                out.push(t);
            }
            return out;
        }
        cur = parent;
    }
    p.to_path_buf()
}

/// Windows `canonicalize` returns `\\?\C:\...`; processes report `C:\...`.
fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => p,
    }
}

pub fn same(a: &Path, b: &Path) -> bool {
    normalize(a) == normalize(b)
}

pub fn is_within(p: &Path, root: &Path) -> bool {
    normalize(p).starts_with(normalize(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_through_symlinked_tempdir() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap().join("x");
        let raw = dir.path().join("x");
        assert!(same(&real, &raw));
        std::fs::create_dir(&raw).unwrap();
        assert!(same(&real, &raw));
    }

    #[test]
    fn within() {
        let dir = tempfile::tempdir().unwrap();
        assert!(is_within(&dir.path().join("a/b"), dir.path()));
        assert!(!is_within(dir.path(), &dir.path().join("a")));
    }
}
