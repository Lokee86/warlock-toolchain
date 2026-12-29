use std::io;

use serde_json::{Value, json};

pub(crate) type Result<T> = std::result::Result<T, Failure>;

/// Operational errors retain the write state even if verification could not run.
#[derive(Debug)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
    pub result: Value,
}

impl Failure {
    pub fn invalid(message: &str) -> Self {
        Self::new("invalid_arguments", message.into())
    }

    pub(crate) fn new(code: &'static str, message: String) -> Self {
        let mut result = receipt(0, 0, "not_run");
        result["phase"] = json!("prepare");
        Self {
            code,
            message,
            result,
        }
    }

    pub(crate) fn io(path: &str, error: io::Error) -> Self {
        Self::new("io_error", format!("{path}: {error}"))
    }

    pub(crate) fn conflict(path: &str, reason: &str) -> Self {
        Self::new("edit_conflict", format!("{path}: {reason}."))
    }

    pub(crate) fn stale(path: &str) -> Self {
        Self::new(
            "stale_review",
            format!("{path}: target changed after review."),
        )
    }
}

pub(crate) fn receipt(files: usize, total: usize, verification: &str) -> Value {
    json!({"write": if files == 0 {"none"} else {"applied"}, "files":files,
        "verification":verification, "checks_run":0, "checks_total":total})
}
