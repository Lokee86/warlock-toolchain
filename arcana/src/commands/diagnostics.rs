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
    let command = arguments.first().map(String::as_str).unwrap_or_default();
    let subcommand = arguments.get(1).map(String::as_str).unwrap_or_default();
    let lookup = matches!(command, "find" | "show" | "refs" | "calls" | "grep");
    let tail = if command.starts_with('-') {
        arguments
    } else {
        arguments.get(1..).unwrap_or_default()
    };
    let mut parser = super::args::Parser::new(tail);
    let mut json = false;
    while let Some(name) = parser.next() {
        if parser.is_option() {
            match name {
                "" => break,
                "json" => {
                    if let Ok(enabled) = parser.boolean("--json") {
                        json = enabled;
                    }
                    continue;
                }
                "format" => {
                    if parser.value("--format") == Ok("json") {
                        return true;
                    }
                    continue;
                }
                _ => {}
            }
        } else if lookup {
            // Lookup treats bare names like "repo" as positional search terms.
            continue;
        }
        let takes_value = diagnostic_option_takes_value(command, subcommand, name, lookup);
        if takes_value {
            let _ = parser.value(name);
        }
    }
    json
}

fn diagnostic_option_takes_value(
    command: &str,
    subcommand: &str,
    name: &str,
    lookup: bool,
) -> bool {
    match command {
        "init" => matches!(name, "repo" | "adapters" | "languages"),
        "rebuild" => matches!(name, "repo" | "languages"),
        "scan" | "doctor" | "status" => name == "repo",
        "watch" => matches!(name, "repo" | "debounce" | "reconcile"),
        "export" => matches!(name, "repo" | "snapshot" | "output" | "languages"),
        "gc" => matches!(name, "repo" | "retain"),
        "languages" => name == "repo" || (subcommand == "set" && name == "languages"),
        "consumer" => consumer_option_takes_value(subcommand, name),
        "grep" => matches!(name, "repo" | "snapshot" | "in" | "path" | "limit"),
        _ if lookup => lookup_option_takes_value(command, name),
        _ => false,
    }
}

fn lookup_option_takes_value(command: &str, name: &str) -> bool {
    matches!(name, "repo" | "snapshot")
        || (command != "show" && name == "limit")
        || (command == "find" && matches!(name, "kind" | "lang" | "language" | "path"))
}

fn consumer_option_takes_value(subcommand: &str, name: &str) -> bool {
    name == "repo"
        || match subcommand {
            "add" => matches!(name, "name" | "command" | "timeout" | "arg"),
            "remove" => name == "name",
            "run" => matches!(name, "name" | "snapshot"),
            _ => false,
        }
}

fn fixed_error_class(lower: &str) -> Option<ExitClass> {
    // Repository paths can contain any text, including a diagnostic phrase.
    if lower.starts_with("resolve repository ")
        || lower.starts_with("find arcana configuration:")
        || lower.starts_with("arcana storage i/o error:")
    {
        return Some(ExitClass::IoError);
    }
    if lower.starts_with("arcana repository not found from ") {
        return Some(ExitClass::StateError);
    }
    // The selector and candidate names are untrusted diagnostic text too.
    if lower.starts_with("arcana node not found: ") || lower.starts_with("arcana node selector ") {
        return Some(ExitClass::OperationalError);
    }
    None
}

fn is_usage_error(lower: &str) -> bool {
    let prefixes = [
        "invalid grep pattern:",
        "invalid consumer name ",
        "repository is not a directory:",
        "invalid value ",
        "invalid --",
        "language list ",
        "consumer requires ",
        "usage:",
    ];
    prefixes.iter().any(|prefix| lower.starts_with(prefix))
        || matches!(
            lower,
            "grep requires a pattern" | "consumer timeout is too large"
        )
        || (lower.starts_with("unknown ")
            && (lower.contains(" option ")
                || lower.contains("command ")
                || lower.starts_with("unknown flag ")))
        || (lower.starts_with("unexpected ") && lower.contains("argument "))
        || lower.contains(" requires --")
        || lower.ends_with(" requires a query or node selector")
        || (lower.starts_with('-') && (lower.contains(" requires ") || lower.contains(" must ")))
}

pub fn classify_error(message: &str) -> ExitClass {
    let lower = message.to_ascii_lowercase();
    if let Some(class) = fixed_error_class(&lower) {
        return class;
    }
    // Check parser errors before matching runtime details. Flag names and
    // user-supplied values can themselves contain words such as "timeout".
    if is_usage_error(&lower) {
        return ExitClass::UsageError;
    }
    if lower.ends_with("arcana repository is already being updated")
        || lower.contains("lock already held")
        || lower.contains("lock is held")
    {
        return ExitClass::LockConflict;
    }
    if lower.contains("timed out") || lower.contains("timeout exceeded") {
        return ExitClass::Timeout;
    }
    if [
        "no current snapshot",
        "invalid arcana ",
        "unsupported arcana ",
        "failed verification",
        "not initialized",
        "missing snapshot",
        "missing current",
        "corrupt",
        "unsupported schema",
        "invalid snapshot",
        "pending publication",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
    {
        return ExitClass::StateError;
    }
    if lower.contains("adapter ") || lower.contains("semantic frontend") {
        return ExitClass::ExternalError;
    }
    if [
        "i/o error",
        "permission denied",
        "no such file or directory",
        "cannot find the path",
        "cannot find the file",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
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
            classify_error("invalid consumer name \"../bad\""),
            ExitClass::UsageError
        );
        for path in [
            "corrupt-dir",
            "timed out",
            "adapter error",
            "lock already held",
            "x requires --foo",
        ] {
            assert_eq!(
                classify_error(&format!("resolve repository {path}: not found")),
                ExitClass::IoError
            );
        }
        assert_eq!(
            classify_error("Arcana repository is already being updated"),
            ExitClass::LockConflict
        );
        assert_eq!(
            classify_error("Arcana repository not found from /app; use --repo or run arcana init"),
            ExitClass::StateError
        );
        assert_eq!(
            classify_error("Arcana has no current snapshot"),
            ExitClass::StateError
        );
        assert_eq!(
            classify_error("Arcana storage I/O error: disk full"),
            ExitClass::IoError
        );
    }
}
