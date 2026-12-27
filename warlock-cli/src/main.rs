use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

mod commands;
mod progress;
mod resolve;

use crate::commands::{
    run_doctor, run_init, run_passthrough, run_review, run_shortcut, run_status, run_sync, run_ui,
    usage_error,
};
use crate::resolve::ToolResolver;

const VERSION: &str = match option_env!("WARLOCK_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

const USAGE: &str = "\
Warlock Toolchain unified CLI

Usage:
  warlock [--bundle <path>] <command> [args...]

Core commands:
  init       Initialize .warlock/ (or pass `--mcp <client>` for MCP config)
  status     Unified repository status across Lexicon, Arcana, Pitlord, and Archivist
  doctor     Verify toolchain binaries, version parity, runtimes, and .warlock/ health
  sync       Run Lexicon scan followed by Arcana graph sync
  watch      Watch repository changes and keep Lexicon incremental state current
  review     Run Pitlord policy/scan and Archivist documentation checks
  find       Search symbols via Lexicon
  impact     Inspect blast radius via Arcana
  query      Run structured Arcana graph queries
  ui         Launch the optional native GUI (`warlock-ui` when installed)

Tool pass-throughs:
  lexicon    Forward all arguments directly to `lexicon`
  arcana     Forward all arguments directly to `arcana`
  cerberus   Forward all arguments directly to `cerberus`
  pitlord    Forward all arguments directly to `pitlord`
  scribe     Forward all arguments directly to `scribe`
  mcp        Forward all arguments directly to `warlock-mcp`

Options:
  --bundle <path>   Resolve toolchain binaries strictly from `<path>/bin` (or WARLOCK_BUNDLE)
  -h, --help        Show this help message
  -V, --version     Print version";

fn main() -> ExitCode {
    let raw: Vec<OsString> = env::args_os().skip(1).collect();
    let (bundle, rest) = match extract_leading_bundle(&raw) {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let Some((first, tail)) = rest.split_first() else {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    };
    let command = first.to_string_lossy();
    let resolver = ToolResolver::new(bundle);
    dispatch(&resolver, command.as_ref(), tail)
}

fn extract_leading_bundle(args: &[OsString]) -> Result<(Option<PathBuf>, &[OsString]), String> {
    if args.first().is_some_and(|arg| arg == "--bundle") {
        let path = args
            .get(1)
            .ok_or_else(|| "missing value for `--bundle`".to_owned())?;
        return Ok((Some(PathBuf::from(path)), &args[2..]));
    }
    Ok((None, args))
}

fn dispatch(resolver: &ToolResolver, command: &str, tail: &[OsString]) -> ExitCode {
    match command {
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        "-V" | "--version" | "version" => {
            println!("warlock {VERSION}");
            ExitCode::SUCCESS
        }
        "doctor" => run_doctor(resolver, tail),
        "init" => run_init(resolver, tail),
        "sync" => run_sync(resolver, tail),
        "status" => run_status(resolver, tail),
        "review" => run_review(resolver, tail),
        "ui" => run_ui(resolver, tail),
        other => dispatch_shortcut_or_passthrough(resolver, other, tail).unwrap_or_else(|| {
            usage_error(&format!(
                "unknown command `{other}`; run `warlock --help` for available commands"
            ))
        }),
    }
}

fn dispatch_shortcut_or_passthrough(
    resolver: &ToolResolver,
    command: &str,
    tail: &[OsString],
) -> Option<ExitCode> {
    let code = match command {
        "watch" => run_shortcut(resolver, "lexicon", "demon", tail),
        "find" => run_shortcut(resolver, "lexicon", "find", tail),
        "impact" => run_shortcut(resolver, "arcana", "impact", tail),
        "query" => run_shortcut(resolver, "arcana", "query", tail),
        "lexicon" => run_passthrough(resolver, "lexicon", tail),
        "arcana" => run_passthrough(resolver, "arcana", tail),
        "cerberus" => run_passthrough(resolver, "cerberus", tail),
        "pitlord" => run_passthrough(resolver, "pitlord", tail),
        "scribe" => run_passthrough(resolver, "scribe", tail),
        "mcp" => run_passthrough(resolver, "warlock-mcp", tail),
        _ => return None,
    };
    Some(code)
}
