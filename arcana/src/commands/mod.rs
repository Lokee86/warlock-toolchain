mod args;
#[cfg(test)]
mod cli_tests;
mod commands_consumer;
mod commands_diagnostics;
mod commands_inspect;
mod commands_lookup;
mod commands_scan;
#[cfg(test)]
mod lookup_tests;
pub use commands_lookup::{lookup_pinned, lookup_symbols};
pub use commands_scan::publication;
mod commands_storage;
pub mod diagnostics;
mod format;
pub mod help;
pub(crate) mod repository;

use std::io::Write;
use warlock_cli_support::Output;

use crate::managed::watch::WatchStop;

use diagnostics::{ExitClass, classify_error, emit_error, json_diagnostics_enabled};

pub fn run(arguments: Vec<String>, stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    run_with_stop(
        arguments,
        stdout,
        stderr,
        &WatchStop::default(),
        Output::default(),
    )
}

/// Executable entry point. Install a process signal handler only for commands
/// that observe cancellation while running a managed operation.
pub fn run_with_signals(
    arguments: Vec<String>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    output: Output,
) -> i32 {
    let stop = WatchStop::default();
    let command = arguments.first().map(String::as_str);
    let subcommand = arguments.get(1).map(String::as_str);
    if matches!(
        (command, subcommand),
        (Some("init" | "scan" | "rebuild" | "watch"), _)
            | (Some("consumer"), Some("run"))
            | (Some("languages"), Some("set"))
    ) {
        let signal = stop.clone();
        if let Err(error) = ctrlc::set_handler(move || signal.stop()) {
            return emit_error(
                stderr,
                command,
                ExitClass::OperationalError,
                &format!("install signal handler: {error}"),
                json_diagnostics_enabled(&arguments),
            );
        }
    }
    run_with_stop(arguments, stdout, stderr, &stop, output)
}

fn run_with_stop(
    arguments: Vec<String>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    stop: &WatchStop,
    output: Output,
) -> i32 {
    let json_diag = json_diagnostics_enabled(&arguments);
    let Some(command) = arguments.first() else {
        if json_diag {
            return emit_error(stderr, None, ExitClass::UsageError, "missing command", true);
        }
        usage(stderr);
        return ExitClass::UsageError.exit_code();
    };
    let tail = &arguments[1..];
    if matches!(command.as_str(), "help" | "-h" | "--help") {
        usage(stdout);
        return 0;
    }
    let Some(result) = dispatch_command(command, tail, stdout, stderr, json_diag, stop, output)
    else {
        let message = format!("unknown command {command:?}");
        if json_diag {
            let name = (!command.starts_with('-')).then_some(command.as_str());
            return emit_error(stderr, name, ExitClass::UsageError, &message, true);
        }
        let _ = writeln!(stderr, "{message}");
        usage(stderr);
        return ExitClass::UsageError.exit_code();
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            let class = classify_error(&error);
            emit_error(stderr, Some(command), class, &error, json_diag)
        }
    }
}

fn dispatch_command(
    command: &str,
    tail: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json_diag: bool,
    stop: &WatchStop,
    output: Output,
) -> Option<Result<(), String>> {
    if let Some(result) = dispatch_scan_and_storage(
        command,
        tail,
        stdout,
        stderr,
        json_diag,
        stop,
        output.clone(),
    ) {
        return Some(result);
    }
    dispatch_query_and_info(command, tail, stdout, output)
}

fn dispatch_scan_and_storage(
    command: &str,
    tail: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json_diag: bool,
    stop: &WatchStop,
    output: Output,
) -> Option<Result<(), String>> {
    let cancelled = || stop.is_stopped();
    let result = match command {
        "init" | "scan" | "rebuild" => {
            commands_scan::publish(command, tail, stdout, stderr, &cancelled, output)
        }
        "watch" => commands_scan::watch(tail, stdout, stderr, json_diag, stop, output),
        "export" => commands_storage::export(tail, stdout, output),
        "gc" => commands_storage::gc(tail, stdout, output),
        "languages" => commands_storage::languages(tail, stdout, &cancelled, output),
        "consumer" => commands_consumer::consumer(tail, stdout, &cancelled, output),
        _ => return None,
    };
    Some(result)
}

fn dispatch_query_and_info(
    command: &str,
    tail: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Option<Result<(), String>> {
    let result = match command {
        "doctor" => commands_diagnostics::doctor(tail, stdout, output),
        "inspect" => commands_inspect::inspect(tail, stdout, output),
        "find" | "show" | "refs" | "calls" => {
            commands_lookup::lookup(command, tail, stdout, output)
        }
        "grep" => commands_lookup::grep(tail, stdout, output),
        "version" => version(stdout),
        _ => return None,
    };
    Some(result)
}

fn version(output: &mut dyn Write) -> Result<(), String> {
    let version = crate::PROJECT_VERSION;
    writeln!(output, "Arcana {version}").map_err(|error| error.to_string())
}

fn usage(output: &mut dyn Write) {
    let _ = writeln!(
        output,
        "Usage: arcana <init|scan|watch|rebuild|export|gc|languages|consumer|doctor|inspect|find|show|refs|calls|grep|version> [options]"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_and_unknown_commands_keep_go_exit_contract() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(run(Vec::new(), &mut stdout, &mut stderr), 2);
        assert!(String::from_utf8(stderr).unwrap().contains("Usage: arcana"));

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(run(vec!["help".into()], &mut stdout, &mut stderr), 0);
        assert!(String::from_utf8(stdout).unwrap().contains("Usage: arcana"));

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(run(vec!["wat".into()], &mut stdout, &mut stderr), 2);
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(stderr.contains("unknown command"));
        assert!(stderr.contains("Usage: arcana"));
    }

    #[test]
    fn version_uses_package_or_override_value() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(run(vec!["version".into()], &mut stdout, &mut stderr), 0);
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            format!("Arcana {}\n", crate::PROJECT_VERSION)
        );
    }

    #[test]
    fn json_flag_emits_structured_diagnostic_envelope_and_exit_class() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let code = run(
            vec!["wat".into(), "--json".into()],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, 2);
        let parsed: serde_json::Value = serde_json::from_slice(&stderr).unwrap();
        assert_eq!(parsed["schema"], "warlock.diagnostic.v1");
        assert_eq!(parsed["tool"], "arcana");
        assert_eq!(parsed["command"], "wat");
        assert_eq!(parsed["code"], "ARCANA_USAGE_ERROR");
        assert_eq!(parsed["exit_class"], "usage_error");
        assert_eq!(parsed["exit_code"], 2);
    }
    #[test]
    fn command_specific_argument_errors_exit_with_usage() {
        for args in [
            vec!["init", "--timeout"],
            vec!["init", "--adapter"],
            vec!["find"],
            vec!["consumer"],
            vec!["consumer", "invalid"],
            vec!["watch", "--debounce", "bad"],
        ] {
            let mut stderr = Vec::new();
            let code = run(
                args.iter().map(|s| s.to_string()).collect(),
                &mut Vec::new(),
                &mut stderr,
            );
            assert_eq!(code, 2, "{args:?}: {}", String::from_utf8_lossy(&stderr));
        }
    }
}
