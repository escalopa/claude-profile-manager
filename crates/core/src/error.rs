use std::path::PathBuf;

/// Every failure the core can report. Messages are written for end users:
/// the CLI and UI print them as-is.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("profile '{0}' not found")]
    NotFound(String),

    #[error("a profile named '{0}' already exists")]
    NameTaken(String),

    #[error("a profile with id '{0}' already exists")]
    SlugTaken(String),

    #[error("invalid profile id '{0}': use 1-32 lowercase letters, digits or '-', starting with a letter or digit, and not 'default'")]
    InvalidSlug(String),

    #[error("profile name must not be empty")]
    EmptyName,

    #[error("unknown color '{0}' (choose one of: {colors})", colors = crate::model::COLORS.join(", "))]
    InvalidColor(String),

    #[error("the note is too long, keep it under {0} characters")]
    NoteTooLong(usize),
    #[error("couldn't prepare the coloured Dock icon: {0}. Turn off coloured icons in Settings, or run `cpm config set dock-icons off`, to open it without")]
    Dock(String),

    #[error("couldn't make the profile icon: {0}")]
    Icon(String),

    #[error("the data folder {0} already exists. Pass --adopt to use it as this profile's data, or pick another id")]
    DataDirExists(PathBuf),

    #[error("the default profile is your normal Claude install and cannot be {0}")]
    DefaultImmutable(&'static str),

    #[error("profile '{0}' is running (pid {1}), quit it first")]
    Running(String, u32),

    #[error("Claude Desktop was not found. Install it or set its path with `cpm config set claude-path <path>`")]
    ClaudeNotFound,

    #[error("{0} is not supported on this system")]
    Unsupported(&'static str),

    #[error("could not launch Claude: {0}")]
    Launch(String),

    #[error("could not move {path} to the trash: {reason}")]
    Trash { path: PathBuf, reason: String },

    #[error(
        "unsupported config key '{0}' (supported: claude-path, window-frames, tray, shortcuts, dock-icons)"
    )]
    UnknownConfigKey(String),

    #[error("invalid value '{value}' for {key} (expected {expected})")]
    InvalidConfigValue {
        key: String,
        value: String,
        expected: &'static str,
    },

    #[error("could not determine the {0} directory for this OS")]
    NoDir(&'static str),

    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{path} is not valid: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) trait IoContext<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| Error::Io {
            path: path.into(),
            source,
        })
    }
}
