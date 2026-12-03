//! Profile identifiers. A slug names the data folders (`Claude-<slug>`), so it
//! is restricted to characters that are safe in paths on every OS.

use crate::error::{Error, Result};
use crate::model::DEFAULT_SLUG;

pub const MAX_LEN: usize = 32;

/// Derives a slug from a display name. Returns `None` when nothing usable is
/// left (e.g. a name written only in non-Latin script).
pub fn slugify(name: &str) -> Option<String> {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
        if out.len() >= MAX_LEN {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    (!out.is_empty() && out != DEFAULT_SLUG).then_some(out)
}

pub fn validate(slug: &str) -> Result<()> {
    let ok = !slug.is_empty()
        && slug.len() <= MAX_LEN
        && slug != DEFAULT_SLUG
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err(Error::InvalidSlug(slug.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_basic() {
        assert_eq!(slugify("Work (Acme)").as_deref(), Some("work-acme"));
        assert_eq!(slugify("  Personal  ").as_deref(), Some("personal"));
        assert_eq!(slugify("A__B--C").as_deref(), Some("a-b-c"));
    }

    #[test]
    fn slugify_rejects_unusable() {
        assert_eq!(slugify("Работа"), None);
        assert_eq!(slugify("Default"), None);
        assert_eq!(slugify("!!!"), None);
    }

    #[test]
    fn slugify_truncates() {
        let s = slugify(&"x".repeat(100)).unwrap();
        assert_eq!(s.len(), MAX_LEN);
    }

    #[test]
    fn validate_rules() {
        assert!(validate("work").is_ok());
        assert!(validate("client-2").is_ok());
        for bad in [
            "",
            "default",
            "Work",
            "-x",
            "a b",
            "a/b",
            "..",
            &"x".repeat(33),
        ] {
            assert!(validate(bad).is_err(), "{bad:?} should be invalid");
        }
    }
}
