mod help;
mod progress;

use std::io::{self, Write};

use progress::{ProgressIndicator, should_enable};
use warlock_cli_support::{Output, prepare};

fn progress_label(command: &str) -> Option<&'static str> {
    Some(match command {
        "init" => "lexicon: initializing repository…",
        "scan" => "lexicon: scanning repository…",
        "rebuild" => "lexicon: rebuilding snapshot…",
        "inspect" => "lexicon: inspecting artifacts…",
        "export" => "lexicon: exporting snapshot…",
        "gc" => "lexicon: pruning snapshots…",
        "status" => "lexicon: checking status…",
        "doctor" => "lexicon: running diagnostics…",
        "find" | "show" | "refs" | "calls" | "grep" => "lexicon: querying snapshot…",
        "languages" | "consumer" => "lexicon: inspecting adapters…",
        _ => return None,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let invocation = match prepare(
        "lexicon",
        args,
        help::TOPICS,
        help::VALUE_FLAGS,
        lexicon_cli::diagnostics::json_diagnostics_enabled,
    ) {
        Ok(invocation) => invocation,
        Err(code) => std::process::exit(code.into()),
    };
    let code = run(invocation.args, invocation.output.clone());
    invocation.output.finish(code == 0);
    std::process::exit(code);
}

fn run(args: Vec<String>, output: Output) -> i32 {
    let json_mode = lexicon_cli::diagnostics::json_diagnostics_enabled(&args);
    let label = args.first().and_then(|cmd| progress_label(cmd));
    if let (Some(label), true) = (label, output.is_normal() && should_enable(json_mode)) {
        let indicator = ProgressIndicator::start(label, true);
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        let code = lexicon_cli::run(args, &mut out_buf, &mut err_buf);
        indicator.finish();
        let _ = io::stdout().write_all(&out_buf);
        let _ = io::stderr().write_all(&err_buf);
        return code;
    }
    lexicon_cli::run_with_output(args, &mut io::stdout(), &mut io::stderr(), output)
}
