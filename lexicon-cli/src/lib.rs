mod args;
mod commands_consumer;
mod commands_diagnostics;
mod commands_inspect;
mod commands_lookup;
mod commands_scan;
mod commands_storage;
pub mod diagnostics;
mod format;
mod repository;

use std::io::Write;
use warlock_cli_support::Output;

use diagnostics::{ExitClass, classify_error, emit_error, json_diagnostics_enabled};

pub fn run(arguments: Vec<String>, stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    run_with_output(arguments, stdout, stderr, Output::default())
}

pub fn run_with_output(
    arguments: Vec<String>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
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
    let Some(result) = dispatch_command(command, tail, stdout, stderr, json_diag, output) else {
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
    output: Output,
) -> Option<Result<(), String>> {
    if let Some(result) =
        dispatch_scan_and_storage(command, tail, stdout, stderr, json_diag, output.clone())
    {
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
    output: Output,
) -> Option<Result<(), String>> {
    let result = match command {
        "init" => commands_scan::init(tail, stdout, output),
        "scan" => commands_scan::scan(tail, stdout, output),
        "demon" => commands_scan::demon(tail, stdout, stderr, json_diag, output),
        "rebuild" => commands_scan::rebuild(tail, stdout, output),
        "export" => commands_storage::export(tail, stdout, output),
        "gc" => commands_storage::gc(tail, stdout, output),
        "languages" => commands_storage::languages(tail, stdout, output),
        "consumer" => commands_consumer::consumer(tail, stdout, output),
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
        "status" => commands_diagnostics::status(tail, stdout, output),
        "doctor" => commands_diagnostics::doctor(tail, stdout, output),
        "inspect" => commands_inspect::inspect(tail, stdout, output),
        "find" => commands_lookup::find(tail, stdout, output),
        "show" => commands_lookup::show(tail, stdout, output),
        "refs" => commands_lookup::refs(tail, stdout, output),
        "calls" => commands_lookup::calls(tail, stdout, output),
        "grep" => commands_lookup::grep(tail, stdout, output),
        "version" => version(stdout),
        _ => return None,
    };
    Some(result)
}

fn version(output: &mut dyn Write) -> Result<(), String> {
    let version = env!("LEXICON_VERSION");
    writeln!(output, "lexicon version {version}").map_err(|error| error.to_string())
}

fn usage(output: &mut dyn Write) {
    let _ = writeln!(
        output,
        "Usage: lexicon <init|scan|demon|rebuild|export|gc|languages|consumer|status|doctor|inspect|find|show|refs|calls|grep|version> [options]"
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
        assert!(
            String::from_utf8(stderr)
                .unwrap()
                .contains("Usage: lexicon")
        );

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(run(vec!["help".into()], &mut stdout, &mut stderr), 0);
        assert!(
            String::from_utf8(stdout)
                .unwrap()
                .contains("Usage: lexicon")
        );

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(run(vec!["wat".into()], &mut stdout, &mut stderr), 2);
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(stderr.contains("unknown command"));
        assert!(stderr.contains("Usage: lexicon"));
    }

    #[test]
    fn version_uses_package_or_override_value() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(run(vec!["version".into()], &mut stdout, &mut stderr), 0);
        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            format!("lexicon version {}\n", env!("LEXICON_VERSION"))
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
        assert_eq!(parsed["tool"], "lexicon");
        assert_eq!(parsed["command"], "wat");
        assert_eq!(parsed["code"], "LEXICON_USAGE_ERROR");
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
            vec!["demon", "--debounce", "bad"],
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
