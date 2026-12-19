use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub message: String,
}

impl Diagnostic {
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Error,
            path: None,
            line: None,
            message: message.into(),
        }
    }

    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Warning,
            path: None,
            line: None,
            message: message.into(),
        }
    }

    pub fn with_location(mut self, path: impl Into<PathBuf>, line: Option<usize>) -> Self {
        self.path = Some(path.into());
        self.line = line;
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.path, self.line) {
            (Some(path), Some(line)) => {
                write!(
                    f,
                    "[{}] {}:{}: {}",
                    self.code,
                    path.display(),
                    line,
                    self.message
                )
            }
            (Some(path), None) => write!(f, "[{}] {}: {}", self.code, path.display(), self.message),
            (None, _) => write!(f, "[{}] {}", self.code, self.message),
        }
    }
}

#[derive(Debug)]
pub enum ArchivistError {
    InvalidConfig(String),
    Io(std::io::Error),
    Conflict(String),
    UnsafePath(String),
}

impl fmt::Display for ArchivistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid config: {msg}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Conflict(msg) => write!(f, "transaction conflict: {msg}"),
            Self::UnsafePath(msg) => write!(f, "unsafe path: {msg}"),
        }
    }
}

impl std::error::Error for ArchivistError {}

impl From<std::io::Error> for ArchivistError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}
