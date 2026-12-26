mod progress;

use std::io::{self, Write};

use progress::{ProgressIndicator, should_enable};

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
        "init" | "config" | "schema" | "new" => "scribe: updating configuration…",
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
        let code = archivist_cli::run(args, &mut out_buf, &mut err_buf);
        indicator.finish();
        let _ = io::stdout().write_all(&out_buf);
        let _ = io::stderr().write_all(&err_buf);
        std::process::exit(code);
    }
    std::process::exit(archivist_cli::run(
        args,
        &mut io::stdout(),
        &mut io::stderr(),
    ));
}
