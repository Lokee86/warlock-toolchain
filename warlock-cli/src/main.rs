use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

mod commands;
mod help;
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

fn main() -> ExitCode {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    let bundle = match extract_leading_bundle(&mut args) {
        Ok(path) => path,
        Err(message) => return usage_error(&message),
    };
    let mut resolver = ToolResolver::new(bundle);

    // A component knows which of its arguments are literal values. Forward
    // those untouched, including help topics and output flags before its name.
    let index = command_index(&args);
    if let Some(tool) = args.get(index).and_then(|a| passthrough(a.to_str()?)) {
        args.remove(index);
        return run_passthrough(&resolver, tool, &args);
    }
    if args.is_empty() {
        args.push("--help".into());
    }
    let invocation = match warlock_cli_support::prepare(
        "warlock",
        args,
        help::TOPICS,
        help::VALUE_FLAGS,
        |args| {
            args.iter().any(|arg| {
                matches!(
                    arg.to_str(),
                    Some("--json" | "-json" | "--json=true" | "-json=true")
                )
            })
        },
    ) {
        Ok(invocation) => invocation,
        Err(code) => return code.into(),
    };
    let Some((command, tail)) = invocation.args.split_first() else {
        return usage_error("missing command. Run warlock --help for available commands.");
    };
    resolver.output = invocation.output;
    let code = dispatch(&resolver, &command.to_string_lossy(), tail);
    resolver.output.finish(code == ExitCode::SUCCESS);
    code
}

fn command_index(args: &[OsString]) -> usize {
    args.iter()
        .take_while(|a| {
            a.to_str().is_some_and(|word| {
                word == "help" || warlock_cli_support::is_output_or_help_flag(word)
            })
        })
        .count()
}

fn extract_leading_bundle(args: &mut Vec<OsString>) -> Result<Option<PathBuf>, String> {
    let index = command_index(args);
    if args.get(index).is_none_or(|arg| arg != "--bundle") {
        return Ok(None);
    }
    let path = args
        .get(index + 1)
        .ok_or("missing value for `--bundle`")?
        .into();
    args.drain(index..=index + 1);
    Ok(Some(path))
}

fn passthrough(name: &str) -> Option<&'static str> {
    match name {
        "lexicon" => Some("lexicon"),
        "arcana" => Some("arcana"),
        "pitlord" => Some("pitlord"),
        "scribe" => Some("scribe"),
        "mcp" => Some("warlock-mcp"),
        _ => None,
    }
}

fn dispatch(resolver: &ToolResolver, command: &str, tail: &[OsString]) -> ExitCode {
    match command {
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
        other => dispatch_shortcut(resolver, other, tail).unwrap_or_else(|| {
            usage_error(&format!(
                "unknown command `{other}`; run `warlock --help` for available commands"
            ))
        }),
    }
}

fn dispatch_shortcut(
    resolver: &ToolResolver,
    command: &str,
    tail: &[OsString],
) -> Option<ExitCode> {
    let code = match command {
        "watch" => run_shortcut(resolver, "arcana", "watch", tail),
        "find" => run_shortcut(resolver, "arcana", "find", tail),
        "impact" => run_shortcut(resolver, "arcana", "impact", tail),
        "query" => run_shortcut(resolver, "arcana", "query", tail),
        "arcana" => run_passthrough(resolver, "arcana", tail),
        "pitlord" => run_passthrough(resolver, "pitlord", tail),
        "scribe" => run_passthrough(resolver, "scribe", tail),
        "mcp" => run_passthrough(resolver, "warlock-mcp", tail),
        _ => return None,
    };
    Some(code)
}
