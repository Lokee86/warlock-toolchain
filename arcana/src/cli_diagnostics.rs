use std::io::Write;
use std::process::ExitCode;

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
    pub const fn exit_code(self) -> u8 {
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
            Self::OperationalError => "ARCANA_OPERATIONAL_ERROR",
            Self::UsageError => "ARCANA_USAGE_ERROR",
            Self::StateError => "ARCANA_STATE_ERROR",
            Self::LockConflict => "ARCANA_LOCK_CONFLICT",
            Self::ExternalError => "ARCANA_EXTERNAL_ERROR",
            Self::Timeout => "ARCANA_TIMEOUT",
            Self::IoError => "ARCANA_IO_ERROR",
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
    if lower.contains("lock")
        && (lower.contains("held") || lower.contains("busy") || lower.contains("acquire"))
    {
        return ExitClass::LockConflict;
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return ExitClass::Timeout;
    }
    if lower.contains("unknown command")
        || lower.contains("unknown flag")
        || lower.contains("missing required")
        || lower.contains("invalid argument")
        || lower.contains("requires a value")
        || lower.contains("expected ")
    {
        return ExitClass::UsageError;
    }
    if lower.contains("snapshot")
        || lower.contains("manifest")
        || lower.contains("not initialized")
        || lower.contains("corrupt")
        || lower.contains("schema")
        || lower.contains("incompatible")
    {
        return ExitClass::StateError;
    }
    if lower.contains("embedding")
        || lower.contains("http")
        || lower.contains("endpoint")
        || lower.contains("connection refused")
    {
        return ExitClass::ExternalError;
    }
    if lower.contains("permission denied")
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
    usage: Option<&str>,
    json_mode: bool,
) -> ExitCode {
    if json_mode {
        let mut obj = Map::new();
        obj.insert("schema".into(), json!(DIAGNOSTIC_SCHEMA));
        obj.insert("tool".into(), json!("arcana"));
        if let Some(cmd) = command {
            obj.insert("command".into(), json!(cmd));
        }
        obj.insert("code".into(), json!(class.code()));
        obj.insert("exit_class".into(), json!(class.as_str()));
        obj.insert("exit_code".into(), json!(class.exit_code()));
        obj.insert("message".into(), json!(message));
        if let Ok(encoded) = serde_json::to_string(&Value::Object(obj)) {
            let _ = writeln!(stderr, "{encoded}");
            return ExitCode::from(class.exit_code());
        }
    }
    match (command, usage) {
        (Some(cmd), Some(usage)) => {
            let _ = writeln!(stderr, "arcana {cmd}: {message}\n\n{usage}");
        }
        (Some(cmd), None) => {
            let _ = writeln!(stderr, "arcana {cmd}: {message}");
        }
        (None, Some(usage)) => {
            let _ = writeln!(stderr, "arcana: {message}\n\n{usage}");
        }
        (None, None) => {
            let _ = writeln!(stderr, "arcana: {message}");
        }
    }
    ExitCode::from(class.exit_code())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_warlock_diagnostic_envelope_in_json_mode() {
        let mut buf = Vec::new();
        let code = emit_error(
            &mut buf,
            Some("query"),
            ExitClass::StateError,
            "missing snapshot",
            None,
            true,
        );
        assert_eq!(code, ExitCode::from(3));
        let parsed: Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(parsed["schema"], "warlock.diagnostic.v1");
        assert_eq!(parsed["tool"], "arcana");
        assert_eq!(parsed["command"], "query");
        assert_eq!(parsed["code"], "ARCANA_STATE_ERROR");
        assert_eq!(parsed["exit_class"], "state_error");
        assert_eq!(parsed["exit_code"], 3);
    }

    #[test]
    fn classifies_error_categories() {
        assert_eq!(
            classify_error("repository lock already held"),
            ExitClass::LockConflict
        );
        assert_eq!(classify_error("request timed out"), ExitClass::Timeout);
        assert_eq!(
            classify_error("corrupt snapshot manifest"),
            ExitClass::StateError
        );
        assert_eq!(
            classify_error("embedding endpoint connection refused"),
            ExitClass::ExternalError
        );
    }
}
