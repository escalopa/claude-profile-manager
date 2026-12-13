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

/// RGB hex for each of [`COLORS`]; the UI's CSS uses the same values.
pub fn color_hex(color: &str) -> Option<&'static str> {
    Some(match color {
        "orange" => "e07b39",
        "red" => "d64545",
        "yellow" => "d9b023",
        "green" => "4caf68",
        "teal" => "2aa198",
        "blue" => "4a7bd0",
        "purple" => "8e5cc9",
        "pink" => "d65c9b",
        "gray" => "8b8f96",
        _ => return None,
    })
}

/// A named, isolated Claude Desktop profile. `slug` is fixed at creation and
/// determines all paths; `name` is display-only so renames never move data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// A label the user types, such as the account's email. cpm never fills it in itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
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
    /// Draw a frame in the profile's colour around its Claude windows (desktop
    /// app). Unset means on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_frames: Option<bool>,
    /// Show the profiles in the menu bar (macOS) or system tray, and keep the app running
    /// there when its window is closed. Unset means on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tray: Option<bool>,
    /// Global keyboard shortcuts that open profile 1 to 9. Unset means off, because they
    /// can clash with other apps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<bool>,
    /// Show each coloured profile's Claude with its own icon in the Dock or taskbar. Unset
    /// means off, because on macOS it runs the profile from a copy of Claude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock_icons: Option<bool>,
    /// Put a "Claude (Name)" entry for each profile where the OS lists apps: Spotlight on
    /// macOS, the Start menu on Windows, the app menu on Linux. Unset means off, because it
    /// adds files outside this tool's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launchers: Option<bool>,
}

/// The on/off settings: config key, and the value used when unset.
pub const SWITCHES: [(&str, bool); 5] = [
    ("window-frames", true),
    ("tray", true),
    ("shortcuts", false),
    ("dock-icons", false),
    ("launchers", false),
];

impl Config {
    pub fn window_frames(&self) -> bool {
        self.window_frames.unwrap_or(true)
    }

    pub fn tray(&self) -> bool {
        self.tray.unwrap_or(true)
    }

    pub fn shortcuts(&self) -> bool {
        self.shortcuts.unwrap_or(false)
    }

    pub fn dock_icons(&self) -> bool {
        self.dock_icons.unwrap_or(false)
    }

    pub fn launchers(&self) -> bool {
        self.launchers.unwrap_or(false)
    }

    /// The stored value of an on/off setting (`None` when unset), by config key.
    pub fn switch(&self, key: &str) -> Option<Option<bool>> {
        Some(match key {
            "window-frames" => self.window_frames,
            "tray" => self.tray,
            "shortcuts" => self.shortcuts,
            "dock-icons" => self.dock_icons,
            "launchers" => self.launchers,
            _ => return None,
        })
    }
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
