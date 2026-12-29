use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

mod commands;
mod help;
mod progress;
mod resolve;

use crate::commands::{
    diagnostic_usage_error, run_doctor, run_init, run_passthrough, run_review, run_shortcut,
    run_status, run_sync, run_ui, usage_error,
};
use crate::resolve::ToolResolver;
use warlock_cli_support::PrepareExit;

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
    // Cerberus has its own argument grammar. Warlock handles only the prefix
    // so a literal child argument can never become a wrapper flag.
    let cerberus_args = args
        .get(index)
        .is_some_and(|name| name == "cerberus")
        .then(|| args.split_off(index + 1));
    if args.is_empty() {
        args.push("--help".into());
    }
    // `warlock review` maps to `pitlord scan` without a policy where
    // `--ratchet` names a file; `pitlord check` keeps it as a switch.
    let literal_flags: &[&str] = if first_command(&args).as_deref() == Some("review")
        && !crate::commands::review_is_check_mode(&args)
    {
        &["--path-prefix", "--ratchet"]
    } else {
        &["--path-prefix"]
    };
    let invocation = match warlock_cli_support::prepare(
        "warlock",
        args,
        help::TOPICS,
        help::VALUE_FLAGS,
        literal_flags,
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
        Err(PrepareExit::Help) => return ExitCode::SUCCESS,
        Err(PrepareExit::UnknownTopic {
            message,
            json_diagnostics,
        }) => {
            let message = message.strip_prefix("warlock: ").unwrap_or(&message);
            return if json_diagnostics {
                diagnostic_usage_error(message)
            } else {
                usage_error(message)
            };
        }
    };
    if let Some(child_args) = cerberus_args {
        let code = run_passthrough(&resolver, "cerberus", &child_args);
        invocation.output.finish(code == ExitCode::SUCCESS);
        return code;
    }
    let Some((command, tail)) = invocation.args.split_first() else {
        return usage_error("missing command. Run warlock --help for available commands.");
    };
    resolver.output = invocation.output;
    let code = dispatch(&resolver, &command.to_string_lossy(), tail);
    resolver.output.finish(code == ExitCode::SUCCESS);
    code
}

fn first_command(args: &[OsString]) -> Option<String> {
    let mut index = 0;
    while index < args.len() {
        let word = args[index].to_string_lossy();
        if word == "help" || warlock_cli_support::is_output_or_help_flag(&word) {
            index += 1;
            continue;
        }
        if word.starts_with('-') {
            if help::VALUE_FLAGS.contains(&word.as_ref()) {
                index += 1;
            }
            index += 1;
            continue;
        }
        return Some(word.into_owned());
    }
    None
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
