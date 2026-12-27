//! Host-neutral Warlock tool definitions and native repository operations.

mod arcana;
mod archivist;
mod catalog;
mod lexicon;
mod manual;
mod pitlord;
mod workspace;

pub use catalog::{Operation, TOOLSET_VERSION, catalog};
pub use manual::{Skill, help, skills};
pub use workspace::{Configuration, PreparedCall, Workspace};

use serde_json::{Value, json};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: String,
    pub message: String,
    outcome: Option<Box<Value>>,
}

impl Error {
    pub(crate) fn new(code: impl Into<String>, message: impl ToString) -> Self {
        Self {
            code: code.into(),
            message: message.to_string(),
            outcome: None,
        }
    }

    pub fn value(&self) -> Value {
        let mut value = self
            .outcome
            .as_deref()
            .cloned()
            .unwrap_or_else(|| json!({}));
        value["error"] = json!({"code": self.code, "message": self.message});
        value
    }

    fn before_edit(mut self) -> Self {
        self.outcome.get_or_insert_with(|| {
            Box::new(json!({
                "write": "none", "files": 0, "verification": "not_run", "checks_run": 0,
            }))
        });
        self
    }
}

impl From<cerberus::Failure> for Error {
    fn from(failure: cerberus::Failure) -> Self {
        Self {
            code: failure.code.into(),
            message: failure.message,
            outcome: Some(Box::new(failure.result)),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.message.fmt(output)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::new("local_error", error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::new("invalid_json", error)
    }
}

/// Preserve decision evidence and artifact handles in bounded agent outputs.
pub fn bounded_result(value: Value, limit: usize) -> Value {
    // MCP 2025-11-25 only preserves objects in structuredContent. Use the same
    // envelope for native host output, leaving the underlying operation intact.
    let value = if value.is_object() {
        value
    } else {
        json!({"result": value})
    };
    let text = value.to_string();
    if text.len() <= limit {
        return value;
    }
    let mut summary = json!({"output_truncated": true});
    for key in [
        "write",
        "verification",
        "files",
        "phase",
        "checks_run",
        "checks_total",
        "check",
        "cleanup_uncertain",
        "proof_cleanup_complete",
        "proof_cleanup_error_count",
        "receipt_error",
        "snapshot",
        "before",
        "after",
        "passed",
        "exit_code",
        "artifact",
        "error",
        "outcomes",
        "diagnostic",
        "truncated",
        "sync_error",
        "state",
        "offset",
        "next_offset",
        "total",
    ] {
        let field = value.get(key).or_else(|| {
            if matches!(key, "offset" | "next_offset" | "total") {
                value["result"].get(key)
            } else {
                None
            }
        });
        if let Some(field) = field {
            let mut field = field.clone();
            if matches!(key, "error" | "sync_error")
                && let Some(message) = field["message"].as_str()
            {
                let end = message.floor_char_boundary(message.len().min(limit / 8));
                if end != message.len() {
                    field["message"] = json!(&message[..end]);
                }
            }
            summary[key] = field;
            if summary.to_string().len() > limit {
                summary
                    .as_object_mut()
                    .expect("summary is an object")
                    .remove(key);
            }
        }
    }
    let hint = if value.get("write").is_some() {
        "Inspect the reported paths before retrying an interrupted edit."
    } else {
        "Narrow the query, use pagination, or set save_report for a Pitlord report."
    };
    if summary.to_string().len() + hint.len() + 12 <= limit {
        summary["hint"] = json!(hint);
    }
    let remaining = limit.saturating_sub(summary.to_string().len() + 13);
    let end = text.floor_char_boundary((remaining / 2).min(text.len()));
    if end > 0 {
        summary["preview"] = json!(&text[..end]);
    }
    summary
}

/// Formats the exact reviewed operation for a standard MCP confirmation form.
pub fn approval_message(name: &str, review: &Value) -> String {
    let mut review = review.clone();
    review.sort_all_objects();
    format!("Approve {name}?\n{review:#}")
}
