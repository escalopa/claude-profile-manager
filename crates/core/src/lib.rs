//! Core of Claude Profile Manager: isolated Claude Desktop profiles that run
//! side by side. Shared by the `cpm` CLI and the desktop UI.
//!
//! A profile is a separate Claude data folder (`--user-data-dir`) plus a
//! separate Claude Code config dir (`CLAUDE_CONFIG_DIR`). The official,
//! unmodified Claude binary is always the one launched.

pub mod account;
pub mod dock;
pub mod doctor;
pub mod error;
pub mod icon;
pub mod launch;
pub mod launchers;
pub mod manager;
pub mod model;
pub mod paths;
pub mod platform;
pub mod process;
pub mod signin;
pub mod slug;
pub mod store;
pub mod terminal;

pub use error::{Error, Result};
pub use manager::{
    CreateOptions, ExistingFolder, FrameTarget, LaunchOutcome, Manager, ProfileView, QuickItem,
    Status,
};
pub use model::{Profile, Target};
pub use platform::system::SystemPlatform;
pub use platform::Platform;

/// A manager for the real OS.
pub fn system() -> Result<Manager<SystemPlatform>> {
    Manager::new(SystemPlatform::new())
}

#[cfg(test)]
mod tests;
