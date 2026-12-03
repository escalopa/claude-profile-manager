use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Reserved identifier for the user's normal Claude install.
pub const DEFAULT_SLUG: &str = "default";

/// Colors the UI can show for a profile.
pub const COLORS: &[&str] = &[
    "orange", "red", "yellow", "green", "teal", "blue", "purple", "pink", "gray",
];

/// A named, isolated Claude Desktop profile. `slug` is fixed at creation and
/// determines all paths; `name` is display-only so renames never move data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub signed_in_at: Option<DateTime<Utc>>,
}

/// `profiles.json`: the list of profiles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Registry {
    pub version: u32,
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            version: 1,
            profiles: Vec::new(),
        }
    }
}

/// `config.json`: user settings for the tool itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    /// Overrides Claude Desktop auto-detection. A `.app` bundle on macOS, or an executable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_path: Option<PathBuf>,
}

/// `state.json`: what the tool launched, used to spot instances that an
/// auto-update relaunched without their profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub launches: BTreeMap<String, LaunchRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchRecord {
    /// Unix seconds.
    pub launched_at: u64,
}

/// Which data set a command acts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// The user's normal Claude install and its default data folder.
    Default,
    Profile(Profile),
}

impl Target {
    pub fn slug(&self) -> &str {
        match self {
            Target::Default => DEFAULT_SLUG,
            Target::Profile(p) => &p.slug,
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Target::Default => "Default",
            Target::Profile(p) => &p.name,
        }
    }
}

pub fn validate_color(color: &str) -> Result<()> {
    if COLORS.contains(&color) {
        Ok(())
    } else {
        Err(Error::InvalidColor(color.to_string()))
    }
}
