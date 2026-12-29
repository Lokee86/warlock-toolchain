use std::{fmt, io};

#[derive(Debug)]
pub enum StorageError {
    Binary(String),
    Json(serde_json::Error),
    Facts(crate::facts::ValidationError),
    Io(io::Error),
    InvalidId(String),
    InvalidObject(&'static str),
    Materialization(String),
    UnsafeIndexDelta(String),
    Operation(String),
    Verification(String),
    Collision(String),
    Busy,
    NoCurrentSnapshot,
    UnsupportedObjectVersion(u64),
    UnsupportedSnapshotVersion(u64),
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binary(message) => write!(formatter, "invalid Arcana binary object: {message}"),
            Self::Json(error) => write!(formatter, "invalid Arcana JSON: {error}"),
            Self::Facts(error) => write!(formatter, "invalid Arcana fact record: {error}"),
            Self::Io(error) => write!(formatter, "Arcana storage I/O error: {error}"),
            Self::InvalidId(id) => write!(formatter, "invalid Arcana content ID {id:?}"),
            Self::InvalidObject(field) => write!(formatter, "invalid Arcana object field {field}"),
            Self::Materialization(message) => {
                write!(formatter, "Arcana materialization failed: {message}")
            }
            Self::UnsafeIndexDelta(message) => {
                write!(formatter, "unsafe incremental index transition: {message}")
            }
            Self::Operation(message) => write!(formatter, "{message}"),
            Self::Verification(id) => write!(formatter, "Arcana content {id} failed verification"),
            Self::Collision(path) => {
                write!(formatter, "content-addressed object collision at {path}")
            }
            Self::Busy => write!(formatter, "Arcana repository is already being updated"),
            Self::NoCurrentSnapshot => write!(formatter, "Arcana has no current snapshot"),
            Self::UnsupportedObjectVersion(version) => {
                write!(formatter, "unsupported Arcana object version {version}")
            }
            Self::UnsupportedSnapshotVersion(version) => {
                write!(formatter, "unsupported Arcana snapshot version {version}")
            }
        }
    }
}

impl std::error::Error for StorageError {}

impl From<io::Error> for StorageError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

impl From<crate::facts::ValidationError> for StorageError {
    fn from(value: crate::facts::ValidationError) -> Self {
        Self::Facts(value)
    }
}
