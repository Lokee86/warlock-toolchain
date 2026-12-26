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
        if arg == "--" {
            break;
        }
        if matches!(
            arg.as_str(),
            "--json" | "-json" | "--format=json" | "-format=json"
        ) {
            return true;
        }
        if matches!(arg.as_str(), "--format" | "-format") {
            if iter
                .next_if(|value| !value.starts_with('-'))
                .is_some_and(|value| value == "json")
            {
                return true;
            }
            continue;
        }
        // Benchmark options also accept values beginning with a single dash.
        if arguments.first().is_some_and(|cmd| cmd == "benchmark")
            && matches!(
                arg.as_str(),
                "--tier"
                    | "--topology"
                    | "--queries"
                    | "--samples"
                    | "--seed"
                    | "--csv"
                    | "--work-dir"
            )
            && iter.peek().is_some_and(|value| !value.starts_with("--"))
        {
            iter.next();
        }
    }
    false
}

fn io_class(error: &std::io::Error) -> ExitClass {
    if error.to_string().starts_with("Arcana state is busy:") {
        ExitClass::LockConflict
    } else if error.kind() == std::io::ErrorKind::InvalidData {
        ExitClass::StateError
    } else if error.kind() == std::io::ErrorKind::TimedOut {
        ExitClass::Timeout
    } else {
        ExitClass::IoError
    }
}

fn state_or_io(error: &(dyn std::error::Error + 'static)) -> ExitClass {
    let mut cause = Some(error);
    while let Some(current) = cause {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            return io_class(io);
        }
        cause = current.source();
    }
    ExitClass::StateError
}

pub fn command_class(error: &arcana::operator::CliCommandError) -> ExitClass {
    use arcana::operator::CliCommandError as Error;
    match error {
        Error::Io(err) => io_class(err),
        Error::Query(_) | Error::Request(_) => ExitClass::OperationalError,
        Error::Protocol(err) => protocol_class(err),
        _ => state_or_io(error),
    }
}

pub fn sync_class(error: &arcana::operator::SyncError) -> ExitClass {
    use arcana::operator::SyncError as Error;
    match error {
        Error::Io(err) => io_class(err),
        Error::Command(err) => command_class(err),
        _ => state_or_io(error),
    }
}

pub fn vector_class(error: &arcana::vector::VectorIndexError) -> ExitClass {
    use arcana::vector::{EmbeddingError, HttpError, VectorIndexError as Error};
    match error {
        Error::Io(err) => io_class(err),
        Error::Embedding(EmbeddingError::Http(HttpError::Io(err)))
            if matches!(
                err.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            ExitClass::Timeout
        }
        Error::Embedding(EmbeddingError::InvalidInput) => ExitClass::UsageError,
        Error::Embedding(_) => ExitClass::ExternalError,
        _ => state_or_io(error),
    }
}

pub fn protocol_class(error: &arcana::protocol::ProtocolError) -> ExitClass {
    state_or_io(error)
}

pub fn benchmark_class(error: &arcana::benchmark::BenchmarkError) -> ExitClass {
    use arcana::benchmark::BenchmarkError as Error;
    match error {
        Error::Io(err) => io_class(err),
        Error::InvalidConfig(_) | Error::GraphSpec(_) => ExitClass::UsageError,
        Error::Packed(_) | Error::Snapshot(_) | Error::Overlay(_) => state_or_io(error),
        _ => ExitClass::OperationalError,
    }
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
    fn missing_format_value_does_not_hide_a_json_flag() {
        for flag in ["--json", "-json"] {
            assert!(json_diagnostics_enabled(&[
                "query".into(),
                "--format".into(),
                flag.into()
            ]));
        }
    }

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
    fn classifies_typed_failures_before_message_text() {
        use arcana::operator::{CliCommandError, SyncError};
        use arcana::vector::{EmbeddingError, HttpError, VectorIndexError};
        use std::io::{Error, ErrorKind};
        assert_eq!(
            sync_class(&SyncError::Io(Error::new(
                ErrorKind::WouldBlock,
                "Arcana state is busy: locked"
            ))),
            ExitClass::LockConflict
        );
        assert_eq!(
            command_class(&CliCommandError::Io(Error::other(
                "unexpected snapshot at timeout.txt"
            ))),
            ExitClass::IoError
        );
        assert_eq!(
            sync_class(&SyncError::InvalidState("expected manifest".into())),
            ExitClass::StateError
        );
        assert_eq!(
            command_class(&CliCommandError::Io(ErrorKind::InvalidData.into())),
            ExitClass::StateError
        );
        let corrupt =
            arcana::repository::RepositorySnapshotError::Io(ErrorKind::InvalidData.into());
        assert_eq!(
            vector_class(&VectorIndexError::Repository(corrupt)),
            ExitClass::StateError
        );
        let packed = arcana::storage::PackedError::Io(ErrorKind::PermissionDenied.into());
        assert_eq!(
            command_class(&CliCommandError::Packed(packed)),
            ExitClass::IoError
        );
        let repo =
            arcana::repository::RepositorySnapshotError::Io(ErrorKind::PermissionDenied.into());
        assert_eq!(
            vector_class(&VectorIndexError::Repository(repo)),
            ExitClass::IoError
        );
        let timed_out = HttpError::Io(ErrorKind::TimedOut.into());
        assert_eq!(
            vector_class(&VectorIndexError::Embedding(EmbeddingError::Http(
                timed_out
            ))),
            ExitClass::Timeout
        );
        assert_eq!(
            vector_class(&VectorIndexError::Embedding(EmbeddingError::Http(
                HttpError::MalformedResponse
            ))),
            ExitClass::ExternalError
        );
    }
}
