use std::io::Write;

use serde_json::{Map, Value, json};

pub const DIAGNOSTIC_SCHEMA: &str = "warlock.diagnostic.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitClass {
    OperationalError,
    UsageError,
    StateError,
    LockConflict,
    ExternalError,
    Timeout,
    IoError,
}

impl ExitClass {
    pub const fn exit_code(self) -> i32 {
        match self {
            Self::OperationalError => 1,
            Self::UsageError => 2,
            Self::StateError => 3,
            Self::LockConflict => 4,
            Self::ExternalError => 5,
            Self::Timeout => 6,
            Self::IoError => 7,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OperationalError => "operational_error",
            Self::UsageError => "usage_error",
            Self::StateError => "state_error",
            Self::LockConflict => "lock_conflict",
            Self::ExternalError => "external_error",
            Self::Timeout => "timeout",
            Self::IoError => "io_error",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::OperationalError => "LEXICON_OPERATIONAL_ERROR",
            Self::UsageError => "LEXICON_USAGE_ERROR",
            Self::StateError => "LEXICON_STATE_ERROR",
            Self::LockConflict => "LEXICON_LOCK_CONFLICT",
            Self::ExternalError => "LEXICON_EXTERNAL_ERROR",
            Self::Timeout => "LEXICON_TIMEOUT",
            Self::IoError => "LEXICON_IO_ERROR",
        }
    }
}

pub fn json_diagnostics_enabled(arguments: &[String]) -> bool {
    if std::env::var("WARLOCK_DIAGNOSTIC_FORMAT")
        .map(|value| value.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
        return true;
    }
    let mut iter = arguments.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg == "--json" || arg == "-json" || arg == "--format=json" || arg == "-format=json" {
            return true;
        }
        if (arg == "--format" || arg == "-format")
            && iter.peek().is_some_and(|next| next.as_str() == "json")
        {
            return true;
        }
    }
    false
}

pub fn classify_error(message: &str) -> ExitClass {
    let lower = message.to_ascii_lowercase();
    // Check parser errors before matching runtime details. Flag names and
    // user-supplied values can themselves contain words such as "timeout".
    if (lower.starts_with("unknown ")
        && (lower.contains(" option ")
            || lower.contains("command ")
            || lower.starts_with("unknown flag ")))
        || (lower.starts_with("unexpected ") && lower.contains("argument "))
        || lower.starts_with("invalid value ")
        || lower.starts_with("invalid --")
        || lower.starts_with("language list ")
        || lower.starts_with("consumer requires ")
        || lower == "consumer timeout is too large"
        || lower.contains(" requires --")
        || lower.ends_with(" requires a query or node selector")
        || (lower.starts_with('-') && (lower.contains(" requires ") || lower.contains(" must ")))
        || lower.starts_with("usage:")
    {
        return ExitClass::UsageError;
    }
    if lower.contains("lexicon repository is already being updated")
        || lower.contains("lock already held")
        || lower.contains("lock is held")
    {
        return ExitClass::LockConflict;
    }
    if lower.contains("timed out") || lower.contains("timeout exceeded") {
        return ExitClass::Timeout;
    }
    if lower.contains("lexicon repository not found")
        || lower.contains("no current snapshot")
        || lower.contains("invalid lexicon ")
        || lower.contains("unsupported lexicon ")
        || lower.contains("failed verification")
        || lower.contains("not initialized")
        || lower.contains("missing snapshot")
        || lower.contains("missing current")
        || lower.contains("corrupt")
        || lower.contains("unsupported schema")
        || lower.contains("invalid snapshot")
        || lower.contains("pending publication")
    {
        return ExitClass::StateError;
    }
    if lower.contains("adapter ") || lower.contains("semantic frontend") {
        return ExitClass::ExternalError;
    }
    if lower.contains("i/o error")
        || lower.contains("permission denied")
        || lower.contains("no such file or directory")
        || lower.contains("cannot find the path")
        || lower.contains("cannot find the file")
    {
        return ExitClass::IoError;
    }
    ExitClass::OperationalError
}

pub fn emit_error(
    stderr: &mut dyn Write,
    command: Option<&str>,
    class: ExitClass,
    message: &str,
    json_mode: bool,
) -> i32 {
    if json_mode {
        let mut obj = Map::new();
        obj.insert("schema".into(), json!(DIAGNOSTIC_SCHEMA));
        obj.insert("tool".into(), json!("lexicon"));
        if let Some(cmd) = command {
            obj.insert("command".into(), json!(cmd));
        }
        obj.insert("code".into(), json!(class.code()));
        obj.insert("exit_class".into(), json!(class.as_str()));
        obj.insert("exit_code".into(), json!(class.exit_code()));
        obj.insert("message".into(), json!(message));
        if let Ok(encoded) = serde_json::to_string(&Value::Object(obj)) {
            let _ = writeln!(stderr, "{encoded}");
            return class.exit_code();
        }
    }
    let _ = writeln!(stderr, "{message}");
    class.exit_code()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_failures_match_storage_diagnostics() {
        assert_eq!(
            classify_error("Lexicon repository is already being updated"),
            ExitClass::LockConflict
        );
        assert_eq!(
            classify_error(
                "Lexicon repository not found from /app; use --repo or run lexicon init"
            ),
            ExitClass::StateError
        );
        assert_eq!(
            classify_error("Lexicon has no current snapshot"),
            ExitClass::StateError
        );
        assert_eq!(
            classify_error("Lexicon storage I/O error: disk full"),
            ExitClass::IoError
        );
    }
}
