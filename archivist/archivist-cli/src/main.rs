mod help;
mod progress;

use std::io::{self, Write};

use progress::{ProgressIndicator, should_enable};
use warlock_cli_support::{Output, PrepareExit, prepare};

fn progress_label(command: &str) -> Option<&'static str> {
    Some(match command {
        "check" => "scribe: checking documentation…",
        "sync" => "scribe: reconciling documentation…",
        "mv" => "scribe: moving document…",
        "search" => "scribe: searching documentation…",
        "get" => "scribe: reading document…",
        "codemap" => "scribe: verifying code maps…",
        "review" => "scribe: resolving review decisions…",
        "undo" => "scribe: undoing last batch…",
        "status" => "scribe: checking status…",
        "init" => "scribe: initializing documentation…",
        "config" => "scribe: reading configuration…",
        "schema" => "scribe: creating starter schemas…",
        "new" => "scribe: creating a document…",
        _ => return None,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let invocation = match prepare(
        "scribe",
        args,
        help::TOPICS,
        help::VALUE_FLAGS,
        &[],
        archivist_cli::json_diagnostics_enabled,
    ) {
        Ok(invocation) => invocation,
        Err(PrepareExit::Help) => std::process::exit(0),
        Err(PrepareExit::UnknownTopic {
            message,
            json_diagnostics,
        }) => std::process::exit(archivist_cli::emit_error(
            &mut std::io::stderr(),
            None,
            archivist_cli::ExitClass::UsageError,
            message.strip_prefix("scribe: ").unwrap_or(&message),
            json_diagnostics,
        )),
    };
    let code = execute(invocation.args, invocation.output.clone());
    invocation.output.finish(code == 0);
    std::process::exit(code);
}

fn execute(args: Vec<String>, output: Output) -> i32 {
    let json_mode = args
        .iter()
        .any(|arg| arg == "--json" || arg == "--json-diagnostics");
    let label = args.first().and_then(|cmd| progress_label(cmd));
    if let Some(label) = label {
        output.verbose(label.trim_start_matches("scribe: "));
        output.detail(format_args!("JSON output={json_mode}"));
    }
    if let (Some(label), true) = (label, output.is_normal() && should_enable(json_mode)) {
        let indicator = ProgressIndicator::start(label, true);
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        let code = archivist_cli::run(args, &mut out_buf, &mut err_buf);
        indicator.finish();
        let _ = io::stdout().write_all(&out_buf);
        let _ = io::stderr().write_all(&err_buf);
        return code;
    }
    archivist_cli::run_with_output(args, &mut io::stdout(), &mut io::stderr(), true, output)
}
