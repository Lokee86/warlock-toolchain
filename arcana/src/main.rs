mod cli_diagnostics;
mod help;
mod progress;

use progress::{ProgressIndicator, should_enable};
use warlock_cli_support::{Output, PrepareExit, prepare};

use std::env;
use std::fs::{self, File};
use std::process::ExitCode;

use arcana::benchmark::{
    BenchmarkCommand, BenchmarkConfig, benchmark_usage, run_mutation_benchmark,
};
use arcana::operator as cli;
use arcana::{PROJECT_NAME, PROJECT_VERSION, about};

fn progress_label(command: &cli::Command) -> Option<&'static str> {
    Some(match command {
        cli::Command::ImportFacts(_) => "arcana: importing facts…",
        cli::Command::UpdateFacts(_) => "arcana: updating snapshot…",
        cli::Command::Repository(args) => return repository_progress_label(args),
        cli::Command::Status(_) => "arcana: checking status…",
        cli::Command::Query(_) | cli::Command::SnapshotQuery(_) => "arcana: running query…",
        cli::Command::Impact(_) => "arcana: computing impact…",
        cli::Command::Vectorize(_) => "arcana: vectorizing graph…",
        cli::Command::SemanticQuery(_) => "arcana: running semantic query…",
        cli::Command::Benchmark(_) => "arcana: running benchmark…",
        _ => return None,
    })
}

fn repository_progress_label(args: &[String]) -> Option<&'static str> {
    Some(match args.first()?.as_str() {
        "init" => "arcana: initializing repository…",
        "scan" => "arcana: scanning repository…",
        "rebuild" => "arcana: rebuilding repository…",
        "inspect" => "arcana: inspecting artifact…",
        "doctor" => "arcana: running diagnostics…",
        "export" => "arcana: exporting facts…",
        "gc" => "arcana: pruning generations…",
        "watch" => return None,
        _ => "arcana: querying index…",
    })
}

fn main() -> ExitCode {
    let mut args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        args.push("--help".into());
    }
    let topics: Vec<warlock_cli_support::Topic> = help::TOPICS
        .iter()
        .chain(arcana::commands::help::TOPICS.iter())
        .cloned()
        .collect();
    let value_flags: Vec<&str> = help::VALUE_FLAGS
        .iter()
        .chain(arcana::commands::help::VALUE_FLAGS.iter())
        .copied()
        .collect();
    let invocation = match prepare("arcana", args, &topics, &value_flags, &["--arg"], |args| {
        cli_diagnostics::json_diagnostics_enabled(args)
            || arcana::commands::diagnostics::json_diagnostics_enabled(args)
    }) {
        Ok(invocation) => invocation,
        Err(PrepareExit::Help) => return ExitCode::SUCCESS,
        Err(PrepareExit::UnknownTopic {
            message,
            json_diagnostics,
        }) => {
            return cli_diagnostics::emit_error(
                &mut std::io::stderr(),
                None,
                cli_diagnostics::ExitClass::UsageError,
                message.strip_prefix("arcana: ").unwrap_or(&message),
                Some(cli::USAGE),
                json_diagnostics,
            );
        }
    };
    let code = run(invocation.args, invocation.output.clone());
    invocation.output.finish(code == ExitCode::SUCCESS);
    code
}

fn run(raw_args: Vec<String>, output: Output) -> ExitCode {
    let json_diag = cli_diagnostics::json_diagnostics_enabled(&raw_args);
    let mut stderr = std::io::stderr();
    let name = raw_args
        .first()
        .filter(|s| !s.starts_with('-'))
        .map(String::as_str);
    let parsed = cli::parse(raw_args.iter().cloned());
    let label = parsed.as_ref().ok().and_then(progress_label);
    let progress = ProgressIndicator::start(
        label.unwrap_or_default(),
        label.is_some() && output.is_normal() && should_enable(json_diag),
    );
    let result = match parsed {
        Ok(cli::Command::Help) => {
            progress.finish();
            println!("{PROJECT_NAME} — {}", about());
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(cli::Command::Version) => {
            progress.finish();
            println!("{PROJECT_NAME} {PROJECT_VERSION}");
            return ExitCode::SUCCESS;
        }
        Ok(cli::Command::Benchmark(arguments)) => {
            progress.finish();
            return run_benchmark_command(arguments, json_diag, output);
        }
        Ok(cli::Command::Repository(args)) => {
            let code = arcana::commands::run_with_signals(
                args,
                &mut std::io::stdout(),
                &mut stderr,
                output,
            );
            progress.finish();
            return ExitCode::from(u8::try_from(code).unwrap_or(1));
        }
        Ok(command) => {
            describe(&command, &output);
            dispatch_command(command)
        }
        Err(error) => {
            progress.finish();
            return cli_diagnostics::emit_error(
                &mut stderr,
                name,
                cli_diagnostics::ExitClass::UsageError,
                &error.to_string(),
                Some(cli::USAGE),
                json_diag,
            );
        }
    };
    progress.finish();
    match result {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err((class, message)) => {
            cli_diagnostics::emit_error(&mut stderr, name, class, &message, None, json_diag)
        }
    }
}

fn describe(command: &cli::Command, output: &Output) {
    match command {
        cli::Command::Status(c) => {
            output.verbose(format_args!("Reading Arcana state {:?}", c.state));
            output.detail(format_args!("Inspecting {:?}", c.state.join("CURRENT")));
        }
        cli::Command::Impact(c) => {
            output.verbose(format_args!("Traversing dependents in {:?}", c.selection));
            output.detail(format_args!(
                "relation filters={} max_depth={:?} limit={:?}",
                c.relations.len(),
                c.max_depth,
                c.limit
            ));
        }
        cli::Command::Query(c) => {
            output.verbose(format_args!("Reading packed graph {:?}", c.graph));
            output.detail(format_args!(
                "catalogue={:?} reverse={} relation={:?}",
                c.catalogue, c.reverse, c.relation
            ));
        }
        cli::Command::ImportFacts(c) => {
            output.verbose(format_args!(
                "Compiling facts {:?} into {:?}",
                c.facts, c.output
            ));
            output.detail(format_args!(
                "adapter={:?} version={:?}",
                c.adapter_name, c.adapter_version
            ));
        }
        cli::Command::UpdateFacts(c) => {
            output.verbose(format_args!(
                "Applying {} changed paths to {:?}",
                c.changed.len(),
                c.base
            ));
            output.detail(format_args!("facts={:?} output={:?}", c.facts, c.output));
        }
        cli::Command::Protocol(c) => {
            output.verbose(format_args!("Opening protocol graph {:?}", c.selection));
            output.detail("Serving arcana.query.v1 over JSON lines");
        }
        cli::Command::Vectorize(c) => {
            output.verbose(format_args!("Building semantic index in {:?}", c.state));
            output.detail(format_args!(
                "batch_size={} batch_concurrency={}",
                c.batch_size, c.batch_concurrency
            ));
        }
        cli::Command::SemanticQuery(c) => {
            output.verbose(format_args!("Searching semantic index in {:?}", c.state));
            output.detail(format_args!(
                "limit={} generation_pinned={}",
                c.limit,
                c.expected_generation.is_some()
            ));
        }
        _ => {}
    }
}

fn dispatch_command(command: cli::Command) -> Result<String, (cli_diagnostics::ExitClass, String)> {
    match command {
        cli::Command::ImportFacts(command) => cli::run_import_facts(&command)
            .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
        cli::Command::SnapshotQuery(command) => cli::run_snapshot_query(&command)
            .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
        cli::Command::Status(command) => {
            cli::run_status(&command).map_err(|e| (cli_diagnostics::io_class(&e), e.to_string()))
        }
        cli::Command::UpdateFacts(command) => cli::run_update_facts(&command)
            .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
        cli::Command::Query(command) => cli::run_query(&command)
            .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
        cli::Command::Impact(command) => cli::run_impact(&command)
            .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
        cli::Command::Vectorize(command) => cli::run_vectorize(&command)
            .map_err(|e| (cli_diagnostics::vector_class(&e), e.to_string())),
        cli::Command::SemanticQuery(command) => cli::run_semantic_query(&command)
            .map_err(|e| (cli_diagnostics::vector_class(&e), e.to_string())),
        cli::Command::Protocol(command) => cli::run_protocol(&command)
            .map(|()| String::new())
            .map_err(|e| (cli_diagnostics::protocol_class(&e), e.to_string())),
        cli::Command::Help
        | cli::Command::Version
        | cli::Command::Benchmark(_)
        | cli::Command::Repository(_) => {
            unreachable!("non-dispatch commands are handled before dispatch")
        }
    }
}

fn run_benchmark_command(arguments: Vec<String>, json_diag: bool, output: Output) -> ExitCode {
    let mut stderr = std::io::stderr();
    let command = match BenchmarkCommand::parse(arguments.iter().map(String::as_str)) {
        Ok(command) => command,
        Err(error) => {
            let message = error.to_string();
            return cli_diagnostics::emit_error(
                &mut stderr,
                Some("benchmark"),
                cli_diagnostics::ExitClass::UsageError,
                &message,
                Some(benchmark_usage()),
                json_diag,
            );
        }
    };
    let config = BenchmarkConfig::new(
        command.graph,
        command.query_count,
        command.sample_count as usize,
        &command.work_dir,
        command.keep_files,
    );
    output.verbose(format_args!(
        "Benchmarking {} queries across {} samples",
        command.query_count, command.sample_count
    ));
    output.detail(format_args!(
        "work_dir={:?} keep_files={}",
        command.work_dir, command.keep_files
    ));
    let progress = ProgressIndicator::start(
        "arcana: running benchmark…",
        output.is_normal() && should_enable(json_diag),
    );
    let report = match run_mutation_benchmark(&config) {
        Ok(report) => report,
        Err(error) => {
            progress.finish();
            let message = error.to_string();
            let class = cli_diagnostics::benchmark_class(&error);
            return cli_diagnostics::emit_error(
                &mut stderr,
                Some("benchmark"),
                class,
                &message,
                None,
                json_diag,
            );
        }
    };

    progress.finish();
    print!("{}", report.human_summary());
    if let Some(path) = command.csv_path {
        if let Err(error) = write_csv(&report, &path) {
            let message = format!("write {}: {error}", path.display());
            return cli_diagnostics::emit_error(
                &mut stderr,
                Some("benchmark"),
                cli_diagnostics::ExitClass::IoError,
                &message,
                None,
                json_diag,
            );
        }
        println!("raw samples: {}", path.display());
    }
    ExitCode::SUCCESS
}

fn write_csv(
    report: &arcana::benchmark::BenchmarkReport,
    path: &std::path::Path,
) -> Result<(), arcana::benchmark::BenchmarkError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    report.write_csv(File::create(path)?)
}
