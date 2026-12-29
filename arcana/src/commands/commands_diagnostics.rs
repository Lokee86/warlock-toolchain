use super::args::Parser;
use super::repository::resolve_repository;
use std::io::Write;
use warlock_cli_support::Output;

pub fn doctor(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    while let Some(argument) = parser.next() {
        match argument {
            "state" => parser.set_state()?,
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            _ => return Err(format!("unknown doctor option {argument:?}")),
        }
    }
    parser.finish()?;
    let (root, state) = match resolve_repository(repository.as_deref(), parser.state) {
        Ok(root) => root,
        Err(error) => {
            writeln!(stdout, "FAIL repository discovery: {error}")
                .map_err(|write_error| write_error.to_string())?;
            return Err(error);
        }
    };
    output.verbose(format_args!("Checking adapters and consumers for {root:?}"));
    output.detail(format_args!("state={state:?}"));
    let report =
        crate::managed::api::doctor_at(&root, &state).map_err(|error| error.to_string())?;
    write_report(&report, stdout, output.is_quiet())
}

fn write_report(
    report: &crate::managed::api::DoctorReport,
    stdout: &mut dyn Write,
    quiet: bool,
) -> Result<(), String> {
    for check in &report.checks {
        match &check.error {
            Some(error) => writeln!(stdout, "FAIL {}: {error}", check.label),
            None if quiet => continue,
            None => writeln!(stdout, "PASS {}", check.label),
        }
        .map_err(|error| error.to_string())?;
    }
    if report.is_healthy() {
        Ok(())
    } else {
        Err(report
            .failures()
            .filter_map(|check| {
                check
                    .error
                    .as_ref()
                    .map(|error| format!("{}: {error}", check.label))
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }
}
