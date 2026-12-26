mod progress;

use std::io::{self, Write};

use progress::{ProgressIndicator, should_enable};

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
    let json_mode = args
        .iter()
        .any(|arg| arg == "--json" || arg == "--json-diagnostics");
    let label = args.first().and_then(|cmd| progress_label(cmd));
    if let (Some(label), true) = (label, should_enable(json_mode)) {
        let indicator = ProgressIndicator::start(label, true);
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        let code = lexicon_cli::run(args, &mut out_buf, &mut err_buf);
        indicator.finish();
        let _ = io::stdout().write_all(&out_buf);
        let _ = io::stderr().write_all(&err_buf);
        std::process::exit(code);
    }
    std::process::exit(lexicon_cli::run(args, &mut io::stdout(), &mut io::stderr()));
}
