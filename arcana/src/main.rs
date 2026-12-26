mod cli_diagnostics;

use std::env;
use std::fs::{self, File};
use std::process::ExitCode;

use arcana::benchmark::{
    BenchmarkCommand, BenchmarkConfig, benchmark_usage, run_mutation_benchmark,
};
use arcana::operator as cli;
use arcana::{PROJECT_NAME, PROJECT_VERSION, about};

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let json_diag = cli_diagnostics::json_diagnostics_enabled(&raw_args);
    let mut stderr = std::io::stderr();
    let name = raw_args
        .first()
        .filter(|s| !s.starts_with('-'))
        .map(String::as_str);
    let result =
        match cli::parse(raw_args.iter().cloned()) {
            Ok(cli::Command::Help) => {
                println!("{PROJECT_NAME} — {}", about());
                println!("{}", cli::USAGE);
                return ExitCode::SUCCESS;
            }
            Ok(cli::Command::Version) => {
                println!("{PROJECT_NAME} {PROJECT_VERSION}");
                return ExitCode::SUCCESS;
            }
            Ok(cli::Command::Benchmark(arguments)) => {
                return run_benchmark_command(arguments, json_diag);
            }
            Ok(cli::Command::ImportFacts(command)) => cli::run_import_facts(&command)
                .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
            Ok(cli::Command::Sync(command)) => cli::run_sync(&command)
                .map_err(|e| (cli_diagnostics::sync_class(&e), e.to_string())),
            Ok(cli::Command::Status(command)) => cli::run_status(&command)
                .map_err(|e| (cli_diagnostics::sync_class(&e), e.to_string())),
            Ok(cli::Command::UpdateFacts(command)) => cli::run_update_facts(&command)
                .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
            Ok(cli::Command::Query(command)) => cli::run_query(&command)
                .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
            Ok(cli::Command::Impact(command)) => cli::run_impact(&command)
                .map_err(|e| (cli_diagnostics::command_class(&e), e.to_string())),
            Ok(cli::Command::Vectorize(command)) => cli::run_vectorize(&command)
                .map_err(|e| (cli_diagnostics::vector_class(&e), e.to_string())),
            Ok(cli::Command::SemanticQuery(command)) => cli::run_semantic_query(&command)
                .map_err(|e| (cli_diagnostics::vector_class(&e), e.to_string())),
            Ok(cli::Command::Protocol(command)) => cli::run_protocol(&command)
                .map(|()| String::new())
                .map_err(|e| (cli_diagnostics::protocol_class(&e), e.to_string())),
            Err(error) => {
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

fn run_benchmark_command(arguments: Vec<String>, json_diag: bool) -> ExitCode {
    if matches!(arguments.as_slice(), [argument] if argument == "-h" || argument == "--help") {
        println!("{}", benchmark_usage());
        return ExitCode::SUCCESS;
    }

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
    let report = match run_mutation_benchmark(&config) {
        Ok(report) => report,
        Err(error) => {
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
