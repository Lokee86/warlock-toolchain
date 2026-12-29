use std::io::Write;
use std::path::Path;
use warlock_cli_support::Output;

use crate::managed::find_adapter_root;
use arcana_index::lexicon::{
    AdapterHost, ArtifactFile, ArtifactInspectReport, ArtifactInspectRequest, CapabilityLevel,
    FactRecord,
};

use super::args::Parser;
use super::repository::init_repository;

pub fn inspect(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let options = parse_options(arguments)?;
    output.verbose(format_args!(
        "Inspecting {} files with the {:?} adapter",
        options.files.len(),
        options.language
    ));
    let (repository, _) = init_repository(options.repo.as_deref(), None)?;
    let adapter_root = find_adapter_root(&repository, options.adapters.as_deref().map(Path::new))?;
    output.detail(format_args!(
        "repository={repository:?} adapter root={adapter_root:?}"
    ));
    let host = AdapterHost::new(&adapter_root);
    let mut files = Vec::with_capacity(options.files.len());
    for path in &options.files {
        let content = std::fs::read_to_string(repository.join(path))
            .map_err(|error| format!("read {path}: {error}"))?;
        files.push(ArtifactFile {
            path: path.replace('\\', "/"),
            content,
        });
    }
    let request = ArtifactInspectRequest {
        language: options.language.clone(),
        files,
        project_root: Some(repository),
    };
    let report = host
        .inspect_artifact(&request)
        .map_err(|error| error.to_string())?;
    if options.json {
        let encoded =
            serde_json::to_string_pretty(&report.to_value()?).map_err(|error| error.to_string())?;
        writeln!(stdout, "{encoded}").map_err(io_error)?;
        return Ok(());
    }
    write_summary(stdout, &report)
}

struct Options {
    language: String,
    files: Vec<String>,
    repo: Option<String>,
    adapters: Option<String>,
    json: bool,
}

fn parse_options(arguments: &[String]) -> Result<Options, String> {
    let mut parser = Parser::new(arguments);
    let mut language = None;
    let mut files = Vec::new();
    let mut repo = None;
    let mut adapters = None;
    let mut json = false;
    while let Some(argument) = parser.next() {
        if parser.is_option() {
            match argument {
                "language" => language = Some(parser.value("--language")?.to_owned()),
                "repo" => repo = Some(parser.value("--repo")?.to_owned()),
                "adapters" => adapters = Some(parser.value("--adapters")?.to_owned()),
                "json" => json = parser.boolean("--json")?,
                other => return Err(format!("unknown inspect option --{other}")),
            }
        } else {
            files.push(argument.to_owned());
        }
    }
    let language = language.ok_or("inspect requires --language <language>")?;
    if files.is_empty() {
        return Err("inspect requires at least one file".into());
    }
    Ok(Options {
        language,
        files,
        repo,
        adapters,
        json,
    })
}

fn write_summary(stdout: &mut dyn Write, report: &ArtifactInspectReport) -> Result<(), String> {
    writeln!(stdout, "schema: {}", report.schema).map_err(io_error)?;
    writeln!(stdout, "language: {}", report.language).map_err(io_error)?;
    write_capability(stdout, "declarations", report.capabilities.declarations)?;
    write_capability(stdout, "field_types", report.capabilities.field_types)?;
    write_capability(stdout, "visibility", report.capabilities.visibility)?;
    write_capability(stdout, "signatures", report.capabilities.signatures)?;
    write_capability(
        stdout,
        "effective_exports",
        report.capabilities.effective_exports,
    )?;
    for note in &report.context_notes {
        writeln!(stdout, "note: {note}").map_err(io_error)?;
    }
    let nodes = report
        .analysis
        .records
        .iter()
        .filter(|record| matches!(record, FactRecord::Node(_)))
        .count();
    let edges = report
        .analysis
        .records
        .iter()
        .filter(|record| matches!(record, FactRecord::Edge(_)))
        .count();
    let unresolved = report
        .analysis
        .records
        .iter()
        .filter(|record| matches!(record, FactRecord::Unresolved(_)))
        .count();
    writeln!(
        stdout,
        "records: {nodes} nodes, {edges} edges, {unresolved} unresolved"
    )
    .map_err(io_error)
}

fn write_capability(
    stdout: &mut dyn Write,
    name: &str,
    level: CapabilityLevel,
) -> Result<(), String> {
    let label = match level {
        CapabilityLevel::Complete => "complete",
        CapabilityLevel::Declared => "declared",
        CapabilityLevel::Partial => "partial",
        CapabilityLevel::Unknown => "unknown",
        CapabilityLevel::Unsupported => "unsupported",
    };
    writeln!(stdout, "capability {name}: {label}").map_err(io_error)
}

fn io_error(error: std::io::Error) -> String {
    error.to_string()
}
