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
    match cli::parse(raw_args.iter().cloned()) {
        Ok(cli::Command::Help) => {
            println!("{PROJECT_NAME} — {}", about());
            println!("{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        Ok(cli::Command::Version) => {
            println!("{PROJECT_NAME} {PROJECT_VERSION}");
            ExitCode::SUCCESS
        }
        Ok(cli::Command::Benchmark(arguments)) => run_benchmark_command(arguments, json_diag),
        Ok(cli::Command::ImportFacts(command)) => match cli::run_import_facts(&command) {
            Ok(summary) => {
                print!("{summary}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                let message = error.to_string();
                let class = cli_diagnostics::classify_error(&message);
                cli_diagnostics::emit_error(
                    &mut stderr,
                    Some("import-facts"),
                    class,
                    &message,
                    None,
                    json_diag,
                )
            }
        },
        Ok(cli::Command::Sync(command)) => match cli::run_sync(&command) {
            Ok(summary) => {
                print!("{summary}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                let message = error.to_string();
                let class = cli_diagnostics::classify_error(&message);
                cli_diagnostics::emit_error(
                    &mut stderr,
                    Some("sync"),
                    class,
                    &message,
                    None,
                    json_diag,
                )
            }
        },
        Ok(cli::Command::UpdateFacts(command)) => match cli::run_update_facts(&command) {
            Ok(summary) => {
                print!("{summary}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                let message = error.to_string();
                let class = cli_diagnostics::classify_error(&message);
                cli_diagnostics::emit_error(
                    &mut stderr,
                    Some("update-facts"),
                    class,
                    &message,
                    None,
                    json_diag,
                )
            }
        },
        Ok(cli::Command::Query(command)) => match cli::run_query(&command) {
            Ok(output) => {
                print!("{output}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                let message = error.to_string();
                let class = cli_diagnostics::classify_error(&message);
                cli_diagnostics::emit_error(
                    &mut stderr,
                    Some("query"),
                    class,
                    &message,
                    None,
                    json_diag,
                )
            }
        },
        Ok(cli::Command::Vectorize(command)) => match cli::run_vectorize(&command) {
            Ok(summary) => {
                print!("{summary}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                let message = error.to_string();
                let class = cli_diagnostics::classify_error(&message);
                cli_diagnostics::emit_error(
                    &mut stderr,
                    Some("vectorize"),
                    class,
                    &message,
                    None,
                    json_diag,
                )
            }
        },
        Ok(cli::Command::SemanticQuery(command)) => match cli::run_semantic_query(&command) {
            Ok(output) => {
                print!("{output}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                let message = error.to_string();
                let class = cli_diagnostics::classify_error(&message);
                cli_diagnostics::emit_error(
                    &mut stderr,
                    Some("semantic-query"),
                    class,
                    &message,
                    None,
                    json_diag,
                )
            }
        },
        Ok(cli::Command::Protocol(command)) => match cli::run_protocol(&command) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                let message = error.to_string();
                let class = cli_diagnostics::classify_error(&message);
                cli_diagnostics::emit_error(
                    &mut stderr,
                    Some("protocol"),
                    class,
                    &message,
                    None,
                    json_diag,
                )
            }
        },
        Err(error) => {
            let message = error.to_string();
            cli_diagnostics::emit_error(
                &mut stderr,
                raw_args.first().map(String::as_str),
                cli_diagnostics::ExitClass::UsageError,
                &message,
                Some(cli::USAGE),
                json_diag,
            )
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
                Some(&benchmark_usage()),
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
            let class = cli_diagnostics::classify_error(&message);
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
