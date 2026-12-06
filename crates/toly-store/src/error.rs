use std::path::PathBuf;
use thiserror::Error;

/// Errors returned while loading or persisting `toly` configuration and state.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Could not determine the user's home directory from environment variables.
    #[error("unable to resolve HOME directory from environment")]
    MissingHomeDir,

    /// Filesystem read, write, or rename failed.
    #[error("storage I/O error at {path}: {source}")]
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },

    /// TOML config deserialization failed.
    #[error("failed to parse config at {path}: {source}")]
    ConfigParse {
        /// Path to the invalid config file.
        path: PathBuf,
        /// Underlying TOML parser error.
        #[source]
        source: toml::de::Error,
    },

    /// TOML config serialization failed.
    #[error("failed to serialize config: {0}")]
    ConfigSerialize(#[from] toml::ser::Error),

    /// JSON state deserialization failed.
    #[error("failed to parse state at {path}: {source}")]
    StateParse {
        /// Path to the invalid state file.
        path: PathBuf,
        /// Underlying JSON parser error.
        #[source]
        source: serde_json::Error,
    },

    /// JSON state serialization failed.
    #[error("failed to serialize state: {0}")]
    StateSerialize(#[from] serde_json::Error),

    /// The telemetry database failed.
    #[error("telemetry database error at {path}: {source}")]
    Sqlite {
        /// Database file.
        path: PathBuf,
        /// Underlying `SQLite` error.
        #[source]
        source: rusqlite::Error,
    },

    /// The telemetry database was written by a newer toly; this one only reads it.
    #[error(
        "{path} uses telemetry schema {found}, newer than this toly's {supported}; update toly to record telemetry again"
    )]
    NewerTelemetrySchema {
        /// Database file.
        path: PathBuf,
        /// Schema found in the file.
        found: i32,
        /// Newest schema this build writes.
        supported: i32,
    },

    /// Task specification failed validation.
    #[error("invalid task specification: {0}")]
    InvalidTaskSpec(String),

    /// Another task controller already holds the exclusive lock for this worktree.
    #[error("worktree is locked by another running task: {path}")]
    WorktreeBusy {
        /// Canonical worktree path that is currently locked.
        path: PathBuf,
    },
}
