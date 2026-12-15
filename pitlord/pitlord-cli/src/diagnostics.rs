use std::io::Write;

use pitlord_core::PitlordError;
use serde_json::{Map, Value, json};

pub const DIAGNOSTIC_SCHEMA: &str = "warlock.diagnostic.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitClass {
    UsageError,
    StateError,
    ExternalError,
    Timeout,
    IoError,
}

impl ExitClass {
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::UsageError => 2,
            Self::StateError => 3,
            Self::ExternalError => 5,
            Self::Timeout => 6,
            Self::IoError => 7,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UsageError => "usage_error",
            Self::StateError => "state_error",
            Self::ExternalError => "external_error",
            Self::Timeout => "timeout",
            Self::IoError => "io_error",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::UsageError => "PITLORD_USAGE_ERROR",
            Self::StateError => "PITLORD_STATE_ERROR",
            Self::ExternalError => "PITLORD_EXTERNAL_ERROR",
            Self::Timeout => "PITLORD_TIMEOUT",
            Self::IoError => "PITLORD_IO_ERROR",
        }
    }
}

pub fn classify_error(error: &PitlordError) -> ExitClass {
    match error {
        PitlordError::InvalidInput(_) => ExitClass::UsageError,
        PitlordError::Snapshot(_) | PitlordError::Policy(_) => ExitClass::StateError,
        PitlordError::Arcana(_) | PitlordError::Process(_) => ExitClass::ExternalError,
        PitlordError::Timeout(_) => ExitClass::Timeout,
        PitlordError::Io(_) => ExitClass::IoError,
    }
}

pub fn json_diagnostics_enabled(arguments: &[String]) -> bool {
    if std::env::var("WARLOCK_DIAGNOSTIC_FORMAT")
        .map(|value| value.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
    {
        return true;
    }
    let command = arguments.first().map(String::as_str).unwrap_or_default();
    let mut iter = arguments.iter();
    let mut json = false;
    while let Some(arg) = iter.next() {
        if arg == "--" {
            break;
        }
        if matches!(arg.as_str(), "--json" | "-json") {
            return true;
        }
        if matches!(arg.as_str(), "--format" | "-format") {
            if let Some(value) = iter.next() {
                json = value == "json";
            }
            continue;
        }
        if let Some(format) = arg
            .strip_prefix("--format=")
            .or_else(|| arg.strip_prefix("-format="))
        {
            json = format == "json";
            continue;
        }
        if arg.starts_with('-')
            && arg != "-"
            && !arg.contains('=')
            && !matches!(
                (command, arg.trim_start_matches('-')),
                ("check", "no-tighten")
                    | ("diff", "full")
                    | ("calibrate", "fail-on-mismatch" | "skip-revision-check")
            )
        {
            iter.next();
        }
    }
    json
}

pub fn emit_error(
    stderr: &mut dyn Write,
    command: Option<&str>,
    error: &PitlordError,
    json_mode: bool,
) -> u8 {
    let class = classify_error(error);
    let message = error.to_string();
    if json_mode {
        let mut obj = Map::new();
        obj.insert("schema".into(), json!(DIAGNOSTIC_SCHEMA));
        obj.insert("tool".into(), json!("pitlord"));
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
    let _ = writeln!(stderr, "pitlord: {message}");
    class.exit_code()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_typed_pitlord_errors_to_exit_classes_and_json_envelope() {
        assert_eq!(classify_error(&PitlordError::invalid("bad")).exit_code(), 2);
        assert_eq!(
            classify_error(&PitlordError::snapshot("missing")).exit_code(),
            3
        );
        assert_eq!(
            classify_error(&PitlordError::policy("invalid")).exit_code(),
            3
        );
        assert_eq!(
            classify_error(&PitlordError::arcana("failed")).exit_code(),
            5
        );
        assert_eq!(
            classify_error(&PitlordError::timeout("slow")).exit_code(),
            6
        );
        assert_eq!(classify_error(&PitlordError::io("denied")).exit_code(), 7);

        let mut buf = Vec::new();
        let code = emit_error(
            &mut buf,
            Some("check"),
            &PitlordError::snapshot("missing snapshot"),
            true,
        );
        assert_eq!(code, 3);
        let parsed: Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(parsed["schema"], "warlock.diagnostic.v1");
        assert_eq!(parsed["tool"], "pitlord");
        assert_eq!(parsed["command"], "check");
        assert_eq!(parsed["code"], "PITLORD_STATE_ERROR");
        assert_eq!(parsed["exit_class"], "state_error");
        assert_eq!(parsed["exit_code"], 3);
    }
}
