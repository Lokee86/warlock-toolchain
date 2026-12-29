use std::io::Write;
use std::path::{Path, PathBuf};

use lexicon::{Lexicon, WatchOptions, WatchStop, find_adapter_root};
use warlock_cli_support::Output;

use crate::args::{Parser, parse_duration};
use crate::format::{
    parse_language_selection, parse_optional_languages, write_init_report, write_scan_report,
    write_watch_notice,
};
use crate::repository::{init_repository, resolve_repository};

pub fn init(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut adapters = None::<String>;
    let mut languages = None::<String>;
    while let Some(argument) = parser.next() {
        match argument {
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "adapters" => adapters = Some(parser.value("--adapters")?.to_owned()),
            "languages" => languages = Some(parser.value("--languages")?.to_owned()),
            _ => return Err(format!("unknown init option {argument:?}")),
        }
    }
    parser.finish()?;

    let root = init_repository(repository.as_deref())?;
    output.verbose(format_args!("Initializing repository {root:?}"));
    let adapter_root = find_adapter_root(&root, adapters.as_deref().map(Path::new))?;
    output.detail(format_args!(
        "adapter root={adapter_root:?} languages={:?}",
        languages.as_deref().unwrap_or("all")
    ));
    let (_, report) = match languages {
        Some(value) => {
            let selection = parse_language_selection(&value)?;
            Lexicon::initialize_with_languages(&root, &adapter_root, &selection)
        }
        None => Lexicon::initialize(&root, &adapter_root),
    }
    .map_err(|error| error.to_string())?;
    write_init_report(stdout, &root, &report, output.is_quiet()).map_err(|error| error.to_string())
}

pub fn scan(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let root = repo_only("scan", arguments)?;
    output.verbose(format_args!("Scanning repository {root:?} for changes"));
    let lexicon = Lexicon::open(&root).map_err(|error| error.to_string())?;
    output.detail(format_args!(
        "saved adapter root={:?}",
        lexicon.adapter_root()
    ));
    let report = lexicon
        .scan_with_consumer_output(stdout)
        .map_err(|error| error.to_string())?;
    output.verbose(format_args!(
        "Changed files={} analyzed languages={:?}",
        report.changed.len(),
        report.languages
    ));
    if output.is_quiet() && report.changed.is_empty() && report.languages.is_empty() {
        return Ok(());
    }
    write_scan_report(stdout, &report)
}

pub fn rebuild(arguments: &[String], stdout: &mut dyn Write, output: Output) -> Result<(), String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut language_text = None::<String>;
    while let Some(argument) = parser.next() {
        match argument {
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "languages" => language_text = Some(parser.value("--languages")?.to_owned()),
            _ => return Err(format!("unknown rebuild option {argument:?}")),
        }
    }
    parser.finish()?;

    let root = resolve_repository(repository.as_deref())?;
    let languages = parse_optional_languages(language_text.as_deref())?;
    output.verbose(format_args!(
        "Rebuilding {} in {root:?}",
        crate::format::display_language_selection(&languages)
    ));
    let lexicon = Lexicon::open(&root).map_err(|error| error.to_string())?;
    output.detail(format_args!(
        "saved adapter root={:?}",
        lexicon.adapter_root()
    ));
    let report = lexicon
        .rebuild_with_consumer_output(&languages, stdout)
        .map_err(|error| error.to_string())?;
    writeln!(
        stdout,
        "rebuilt libraries: {}",
        crate::format::display_list(&report.languages)
    )
    .map_err(|error| error.to_string())?;
    writeln!(stdout, "snapshot: {}", report.snapshot_id).map_err(|error| error.to_string())
}

fn watch_options(arguments: &[String]) -> Result<(PathBuf, WatchOptions), String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None;
    let mut options = WatchOptions::default();
    while let Some(argument) = parser.next() {
        match argument {
            "repo" => repository = Some(parser.value("--repo")?),
            "debounce" => {
                options.debounce = parse_duration("--debounce", parser.value("--debounce")?)?
            }
            "reconcile" => {
                options.reconcile = parse_duration("--reconcile", parser.value("--reconcile")?)?
            }
            _ => return Err(format!("unknown demon option {argument:?}")),
        }
    }
    parser.finish()?;
    Ok((resolve_repository(repository)?, options))
}

pub fn demon(
    arguments: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json_diag: bool,
    output: Output,
) -> Result<(), String> {
    let (root, options) = watch_options(arguments)?;
    let lexicon = Lexicon::open(&root).map_err(|error| error.to_string())?;
    output.detail(format_args!(
        "debounce={:?} reconcile={:?} adapter root={:?}",
        options.debounce,
        options.reconcile,
        lexicon.adapter_root()
    ));
    if !output.is_quiet() {
        writeln!(stdout, "Lexicon demon watching {}", root.display())
            .map_err(|error| error.to_string())?;
    }

    let stop = WatchStop::default();
    let signal = stop.clone();
    ctrlc::set_handler(move || signal.stop())
        .map_err(|error| format!("install signal handler: {error}"))?;
    lexicon
        .watch(options, &stop, |notice| {
            // A supervisor may stop reading stdout after the startup banner.
            if !json_diag {
                write_watch_notice(stderr, notice, output.is_quiet());
            }
        })
        .map_err(|error| error.to_string())
}

fn repo_only(command: &str, arguments: &[String]) -> Result<PathBuf, String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    while let Some(argument) = parser.next() {
        match argument {
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            _ => return Err(format!("unknown {command} option {argument:?}")),
        }
    }
    parser.finish()?;
    resolve_repository(repository.as_deref())
}
