mod help;
mod progress;

use std::io::{self, Write};
use std::process::ExitCode;

use pitlord_cli::{diagnostics, run_with_output};
use progress::{ProgressIndicator, should_enable};
use warlock_cli_support::{Output, PrepareExit, prepare};

fn progress_label(command: &str) -> Option<&'static str> {
    Some(match command {
        "check" => "pitlord: checking architecture policy…",
        "validate" => "pitlord: validating policy…",
        "schema" => "pitlord: emitting schema…",
        "baseline" => "pitlord: updating baseline…",
        "diff" => "pitlord: diffing findings…",
        "scan" => "pitlord: scanning for findings…",
        "analyze" => "pitlord: analyzing graph…",
        "inspect" => "pitlord: inspecting snapshot…",
        "docs" => "pitlord: checking documentation drift…",
        "calibrate" => "pitlord: calibrating thresholds…",
        "verify-mutation" => "pitlord: verifying mutation…",
        "generate" => "pitlord: generating policy…",
        _ => return None,
    })
}

fn main() -> ExitCode {
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    let command = cli_args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
        .unwrap_or_default();
    let flags = pitlord_cli::value_flags(command);
    let literal_flags = pitlord_cli::literal_value_flags(command);
    let invocation = match prepare(
        "pitlord",
        cli_args,
        help::TOPICS,
        flags,
        literal_flags,
        diagnostics::json_diagnostics_enabled,
    ) {
        Ok(invocation) => invocation,
        Err(PrepareExit::Help) => return ExitCode::SUCCESS,
        Err(PrepareExit::UnknownTopic {
            message,
            json_diagnostics,
        }) => {
            let mut stderr = std::io::stderr();
            let error = pitlord_core::PitlordError::invalid(
                message.strip_prefix("pitlord: ").unwrap_or(&message),
            );
            let code = diagnostics::emit_error(&mut stderr, None, &error, json_diagnostics);
            return code.into();
        }
    };
    let code = execute(&invocation.args, invocation.output.clone());
    invocation.output.finish(code == ExitCode::SUCCESS);
    code
}

fn execute(cli_args: &[String], output: Output) -> ExitCode {
    let json_diag = diagnostics::json_diagnostics_enabled(cli_args);
    let json_mode = json_diag || cli_args.iter().any(|arg| arg == "--json");
    let command = cli_args
        .first()
        .filter(|s| !s.starts_with('-'))
        .map(String::as_str);
    let label = command.and_then(progress_label);
    if label.is_some() && output.is_normal() && should_enable(json_mode) {
        let indicator = ProgressIndicator::start(label.unwrap_or_default(), true);
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        let result = run_with_output(cli_args, &mut out_buf, &mut err_buf, output);
        indicator.finish();
        let mut stdout = io::stdout().lock();
        let mut stderr = io::stderr().lock();
        let _ = stdout.write_all(&out_buf);
        let _ = stderr.write_all(&err_buf);
        return match result {
            Ok(code) => ExitCode::from(code),
            Err(err) => {
                let code = diagnostics::emit_error(&mut stderr, command, &err, json_diag);
                ExitCode::from(code)
            }
        };
    }
    if let Some(label) = label {
        output.verbose(label.trim_start_matches("pitlord: "));
        output.detail(format_args!("JSON diagnostics={json_diag}"));
    }
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    match run_with_output(cli_args, &mut stdout, &mut stderr, output) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            let code = diagnostics::emit_error(&mut stderr, command, &err, json_diag);
            ExitCode::from(code)
        }
    }
}
