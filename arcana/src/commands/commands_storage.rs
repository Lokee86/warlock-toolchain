use std::io::Write;
use std::path::Path;
use warlock_cli_support::Output;

use crate::managed::{Arcana, ScanOutcome, Store};

use super::args::{Parser, parse_usize};
use super::format::{
    display_language_selection, parse_language_selection, parse_optional_languages,
};
use super::repository::resolve_repository;

pub fn export(
    arguments: &[String],
    stdout: &mut dyn Write,
    messages: Output,
) -> Result<(), String> {
    let ExportOptions {
        repository,
        state: state_option,
        output,
        snapshot,
        language_text,
    } = export_options(arguments)?;
    let (root, state) = resolve_repository(repository.as_deref(), state_option)?;
    let languages = parse_optional_languages(language_text.as_deref())?;
    messages.verbose(format_args!(
        "Exporting snapshot {snapshot:?} to {output:?}"
    ));
    messages.detail(format_args!(
        "repository={root:?} languages={}",
        display_language_selection(&languages)
    ));
    Store::new(state)
        .export(&snapshot, Path::new(&output), &languages)
        .map_err(|error| error.to_string())?;
    writeln!(stdout, "exported snapshot {snapshot} to {output}").map_err(|error| error.to_string())
}

pub fn gc(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let GcFlags {
        repository,
        state: state_option,
        retain,
        dry_run,
    } = gc_options(arguments)?;
    let (root, state) = resolve_repository(repository.as_deref(), state_option)?;
    let store = Store::new(state);
    output.verbose(format_args!(
        "Garbage collection dry_run={dry_run} retain={retain}"
    ));
    output.detail(format_args!("repository={root:?}"));
    let result = store
        .garbage_collect(retain, dry_run)
        .map_err(|error| error.to_string())?;
    let mode = if result.dry_run {
        "would delete"
    } else {
        "deleted"
    };
    writeln!(
        stdout,
        "{mode} {} generations, {} snapshots and {} objects",
        result.deleted_generations.len(),
        result.deleted_snapshots.len(),
        result.deleted_objects.len() + result.deleted_topology_objects.len()
    )
    .map_err(|error| error.to_string())?;
    for id in &result.deleted_interstack_proofs {
        writeln!(stdout, "{mode} interstack proof {id}").map_err(|error| error.to_string())?;
    }
    if !result.proof_cleanup_errors.is_empty() {
        return Err(format!(
            "interstack proof cleanup I/O error: {}",
            result.proof_cleanup_errors.join(", ")
        ));
    }
    Ok(())
}

pub fn languages(
    arguments: &[String],
    stdout: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    output: Output,
) -> Result<(), String> {
    if arguments.first().is_some_and(|value| value == "set") {
        return languages_set(&arguments[1..], stdout, cancelled, output);
    }
    let arguments = if arguments.first().is_some_and(|value| value == "list") {
        &arguments[1..]
    } else {
        arguments
    };
    let (root, state) = super::repository::repo_only("languages", arguments)?;
    output.verbose("Reading enabled languages");
    output.detail(format_args!("repository={root:?}"));
    let config = crate::managed::config::load_at(&state)?;
    writeln!(
        stdout,
        "enabled languages: {}",
        display_language_selection(&config.enabled_languages)
    )
    .map_err(|error| error.to_string())
}

fn languages_set(
    arguments: &[String],
    stdout: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    output: Output,
) -> Result<(), String> {
    let (repository, state_option, language_text) = languages_set_options(arguments)?;
    let (root, state) = resolve_repository(repository.as_deref(), state_option)?;
    let selection = parse_language_selection(&language_text)?;
    output.verbose("Saving language selection and rescanning");
    output.detail(format_args!(
        "repository={root:?} languages={}",
        display_language_selection(&selection)
    ));
    if cancelled() {
        return Err("Arcana language update cancelled".into());
    }
    crate::managed::config::update_enabled_languages_at(&root, &state, &selection)?;
    let arcana = Arcana::open_at(&root, &state, None).map_err(|error| error.to_string())?;
    let ScanOutcome::Completed(report) = arcana
        .refresh_with_cancel(None, None, Some(stdout), cancelled)
        .map_err(|error| error.to_string())?
    else {
        return Err("Arcana scan cancelled after saving language settings".into());
    };
    writeln!(
        stdout,
        "enabled languages: {}",
        display_language_selection(&selection)
    )
    .map_err(|error| error.to_string())?;
    writeln!(stdout, "snapshot: {}", report.snapshot_id).map_err(|error| error.to_string())
}

struct ExportOptions<'a> {
    repository: Option<String>,
    state: Option<&'a str>,
    output: String,
    snapshot: String,
    language_text: Option<String>,
}

fn export_options(arguments: &[String]) -> Result<ExportOptions<'_>, String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut output = None::<String>;
    let mut snapshot = "CURRENT".to_owned();
    let mut language_text = None::<String>;
    while let Some(argument) = parser.next() {
        match argument {
            "state" => parser.set_state()?,
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "output" => output = Some(parser.value("--output")?.to_owned()),
            "snapshot" => snapshot = parser.value("--snapshot")?.to_owned(),
            "languages" => language_text = Some(parser.value("--languages")?.to_owned()),
            _ => return Err(format!("unknown export option {argument:?}")),
        }
    }
    parser.finish()?;
    let output = output
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "export requires --output".to_owned())?;
    Ok(ExportOptions {
        repository,
        state: parser.state,
        output,
        snapshot,
        language_text,
    })
}

struct GcFlags<'a> {
    repository: Option<String>,
    state: Option<&'a str>,
    retain: usize,
    dry_run: bool,
}

fn gc_options(arguments: &[String]) -> Result<GcFlags<'_>, String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut retain = 20_usize;
    let mut dry_run = false;
    while let Some(argument) = parser.next() {
        match argument {
            "state" => parser.set_state()?,
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "retain" => retain = parse_usize("--retain", parser.value("--retain")?)?,
            "dry-run" => dry_run = parser.boolean("--dry-run")?,
            _ => return Err(format!("unknown gc option {argument:?}")),
        }
    }
    parser.finish()?;

    Ok(GcFlags {
        repository,
        state: parser.state,
        retain,
        dry_run,
    })
}

fn languages_set_options(
    arguments: &[String],
) -> Result<(Option<String>, Option<&str>, String), String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut language_text = None::<String>;
    while let Some(argument) = parser.next() {
        match argument {
            "state" => parser.set_state()?,
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "languages" => language_text = Some(parser.value("--languages")?.to_owned()),
            _ => return Err(format!("unknown languages set option {argument:?}")),
        }
    }
    parser.finish()?;
    let language_text =
        language_text.ok_or_else(|| "languages set requires --languages".to_owned())?;
    Ok((repository, parser.state, language_text))
}
