use std::io::Write;
use std::time::Duration;

use crate::managed::{
    CONSUMER_VERSION, ConsumerDefinition, add_consumer_definition,
    consumer::run_consumer_pinned_with_cancel, list_consumer_paths, remove_consumer_definition,
};

use warlock_cli_support::Output;

use super::args::{Parser, parse_duration};
use super::format::consumer_file_name;
use super::repository::resolve_repository;

pub fn consumer(
    arguments: &[String],
    stdout: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    output: Output,
) -> Result<(), String> {
    let Some(command) = arguments.first() else {
        return Err("consumer requires list, add, remove, or run".into());
    };
    match command.as_str() {
        "list" => list(&arguments[1..], stdout, output),
        "add" => add(&arguments[1..], stdout, output),
        "remove" => remove(&arguments[1..], stdout, output),
        "run" => run(&arguments[1..], stdout, cancelled, output),
        _ => Err(format!("unknown consumer command {command:?}")),
    }
}

fn list(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let (root, state) = super::repository::repo_only("consumer list", arguments)?;
    output.verbose("Listing saved consumers");
    output.detail(format_args!("repository={root:?}"));
    for path in list_consumer_paths(&state).map_err(|error| error.to_string())? {
        if let Some(stem) = path.file_stem().and_then(|value| value.to_str()) {
            writeln!(stdout, "{stem}").map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn add(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let AddOptions {
        repository,
        state,
        name,
        command,
        timeout,
        args,
    } = add_options(arguments)?;
    let (root, state) = resolve_repository(repository.as_deref(), state)?;
    let file_name = consumer_file_name(&name)?;
    let timeout_nanos = u64::try_from(timeout.as_nanos())
        .map_err(|_| "consumer timeout is too large".to_owned())?;
    output.verbose(format_args!("Registering consumer {name:?}"));
    output.detail(format_args!(
        "repository={root:?} argument count={}",
        args.len()
    ));
    add_consumer_definition(
        &state,
        &file_name,
        &ConsumerDefinition {
            version: CONSUMER_VERSION,
            command,
            args,
            timeout_nanos,
        },
    )
    .map_err(|error| error.to_string())?;
    writeln!(
        stdout,
        "registered consumer: {}",
        file_name.trim_end_matches(".json")
    )
    .map_err(|error| error.to_string())
}

struct AddOptions<'a> {
    repository: Option<String>,
    state: Option<&'a str>,
    name: String,
    command: String,
    timeout: Duration,
    args: Vec<String>,
}

#[derive(Default)]
struct AddFlags {
    repository: Option<String>,
    name: Option<String>,
    command: Option<String>,
    timeout: Duration,
    args: Vec<String>,
}

impl AddFlags {
    fn set(&mut self, argument: &str, parser: &mut Parser<'_>) -> Result<(), String> {
        match argument {
            "state" => parser.set_state()?,
            "repo" => self.repository = Some(parser.value("--repo")?.to_owned()),
            "name" => self.name = Some(parser.value("--name")?.to_owned()),
            "command" => self.command = Some(parser.value("--command")?.to_owned()),
            "timeout" => self.timeout = parse_duration("--timeout", parser.value("--timeout")?)?,
            "arg" => self.args.push(parser.value("--arg")?.to_owned()),
            _ => return Err(format!("unknown consumer add option {argument:?}")),
        }
        Ok(())
    }
}

fn add_options(arguments: &[String]) -> Result<AddOptions<'_>, String> {
    let mut parser = Parser::new(arguments);
    let mut flags = AddFlags::default();
    while let Some(argument) = parser.next() {
        flags.set(argument, &mut parser)?;
    }
    parser.finish()?;
    let (name, command) = required_consumer_command(flags.name, flags.command)?;
    Ok(AddOptions {
        repository: flags.repository,
        state: parser.state,
        name,
        command,
        timeout: flags.timeout,
        args: flags.args,
    })
}

fn required_consumer_command(
    name: Option<String>,
    command: Option<String>,
) -> Result<(String, String), String> {
    let name = name
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "consumer add requires --name and --command".to_owned())?;
    let command = command
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "consumer add requires --name and --command".to_owned())?;
    Ok((name, command))
}

fn remove(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut name = None::<String>;
    while let Some(argument) = parser.next() {
        match argument {
            "state" => parser.set_state()?,
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "name" => name = Some(parser.value("--name")?.to_owned()),
            _ => return Err(format!("unknown consumer remove option {argument:?}")),
        }
    }
    parser.finish()?;
    let name = name
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "consumer remove requires --name".to_owned())?;
    let (root, state) = resolve_repository(repository.as_deref(), parser.state)?;
    let file_name = consumer_file_name(&name)?;
    output.verbose(format_args!("Removing consumer {name:?}"));
    output.detail(format_args!("repository={root:?}"));
    remove_consumer_definition(&state, &file_name).map_err(|error| error.to_string())?;
    writeln!(
        stdout,
        "removed consumer: {}",
        file_name.trim_end_matches(".json")
    )
    .map_err(|error| error.to_string())
}

fn run(
    arguments: &[String],
    stdout: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    output: Output,
) -> Result<(), String> {
    let RunOptions {
        repository,
        state: state_option,
        name,
        generation,
    } = run_options(arguments)?;
    let (root, state) = resolve_repository(repository.as_deref(), state_option)?;
    output.verbose(format_args!("Running consumer {name:?}"));
    let pin =
        crate::publication::pin_repository(&root, &state, generation).map_err(|e| e.to_string())?;
    output.detail(format_args!(
        "repository={root:?} generation={}",
        pin.generation
    ));
    let file_name = consumer_file_name(&name)?;
    run_consumer_pinned_with_cancel(&root, &pin, &file_name, Some(stdout), cancelled)
        .map_err(|error| error.to_string())?;
    writeln!(
        stdout,
        "consumer {} processed generation {}",
        file_name.trim_end_matches(".json"),
        pin.generation
    )
    .map_err(|error| error.to_string())
}

struct RunOptions<'a> {
    repository: Option<String>,
    state: Option<&'a str>,
    name: String,
    generation: Option<&'a str>,
}

fn run_options(arguments: &[String]) -> Result<RunOptions<'_>, String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut name = None::<String>;
    let mut generation = None;
    while let Some(argument) = parser.next() {
        match argument {
            "state" => parser.set_state()?,
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "name" => name = Some(parser.value("--name")?.to_owned()),
            "generation" => generation = Some(parser.value("--generation")?),
            _ => return Err(format!("unknown consumer run option {argument:?}")),
        }
    }
    parser.finish()?;
    let name = name
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "consumer run requires --name".to_owned())?;
    Ok(RunOptions {
        repository,
        state: parser.state,
        name,
        generation,
    })
}
