use std::io::Write;
use std::path::Path;
use std::time::Duration;

use crate::managed::{
    AdapterHost, Arcana, ArcanaError, ScanOutcome, ScanReport, WatchNotice, WatchOptions,
    WatchSource, WatchStop, find_adapter_root,
};

use warlock_cli_support::Output;

use super::args::{Parser, parse_duration};
use super::format::{
    display_language_selection, parse_language_selection, parse_optional_languages,
    write_scan_report, write_watch_notice,
};
use super::repository::{init_repository, resolve_repository};

#[derive(Default)]
struct Options<'a> {
    repo: Option<&'a str>,
    state: Option<&'a str>,
    adapters: Option<&'a str>,
    languages: Option<&'a str>,
    strict: bool,
    json: bool,
}

fn options<'a>(command: &str, arguments: &'a [String]) -> Result<Options<'a>, String> {
    let mut parser = Parser::new(arguments);
    let mut flags = Options::default();
    while let Some(arg) = parser.next() {
        flags.set(command, arg, &mut parser)?;
    }
    parser.finish()?;
    flags.state = parser.state;
    Ok(flags)
}

impl<'a> Options<'a> {
    fn set(&mut self, command: &str, arg: &str, parser: &mut Parser<'a>) -> Result<(), String> {
        match arg {
            "repo" => self.repo = Some(parser.value("--repo")?),
            "state" => parser.set_state()?,
            "adapters" if command == "init" => self.adapters = Some(parser.value("--adapters")?),
            "languages" if command != "scan" => self.languages = Some(parser.value("--languages")?),
            "fail-on-warnings" => self.strict = parser.boolean("--fail-on-warnings")?,
            "json" => self.json = parser.boolean("--json")?,
            _ => return Err(format!("unknown {command} option {arg:?}")),
        }
        Ok(())
    }
}

pub fn publish(
    command: &str,
    arguments: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    output: Output,
) -> Result<(), String> {
    let flags = options(command, arguments)?;
    let report = if command == "init" {
        initialize(&flags, stdout, cancelled, &output)?
    } else {
        publish_existing(command, &flags, stdout, stderr, cancelled, &output)?
    };
    if output.is_quiet() && report.changed.is_empty() && report.languages.is_empty() {
        return Ok(());
    }
    if flags.json {
        writeln!(stdout, "{}", publication(&report)).map_err(|e| e.to_string())
    } else {
        write_scan_report(stdout, &report)
    }
}

fn initialize(
    flags: &Options<'_>,
    stdout: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    output: &Output,
) -> Result<ScanReport, String> {
    let (root, state) = init_repository(flags.repo, flags.state)?;
    output.verbose(format_args!("Initializing repository {root:?}"));
    let adapter_root = find_adapter_root(&root, flags.adapters.map(Path::new))?;
    output.detail(format_args!(
        "adapter root={adapter_root:?} languages={:?}",
        flags.languages.unwrap_or("all")
    ));
    let languages = flags.languages.map(parse_language_selection).transpose()?;
    let (_, report) = Arcana::initialize_at_with_cancel(
        &root,
        &state,
        AdapterHost::new(adapter_root),
        languages.as_deref(),
        flags.strict,
        cancelled,
    )
    .map_err(|e| publication_error(e, flags.json, stdout))?
    .ok_or_else(|| "Arcana initialization cancelled".to_owned())?;
    if !flags.json && !output.is_quiet() {
        writeln!(stdout, "initialized Arcana: {}", root.display()).map_err(|e| e.to_string())?;
    }
    Ok(report)
}

fn publish_existing(
    command: &str,
    flags: &Options<'_>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancelled: &dyn Fn() -> bool,
    output: &Output,
) -> Result<ScanReport, String> {
    let (root, state) = resolve_repository(flags.repo, flags.state)?;
    let languages = (command == "rebuild")
        .then(|| parse_optional_languages(flags.languages))
        .transpose()?;
    let action = if command == "rebuild" {
        format!(
            "Rebuilding {} in {root:?}",
            display_language_selection(languages.as_deref().unwrap_or(&[]))
        )
    } else {
        format!("Scanning repository {root:?} for changes")
    };
    output.verbose(&action);
    let arcana = Arcana::open_at(&root, &state, None)
        .map_err(|e| e.to_string())?
        .with_warning_policy(flags.strict);
    output.detail(format_args!("adapter root={:?}", arcana.adapter_root()));
    let out: &mut dyn Write = if flags.json { stderr } else { &mut *stdout };
    let outcome = arcana
        .refresh_with_cancel(None, languages.as_deref(), Some(out), cancelled)
        .map_err(|e| publication_error(e, flags.json, stdout))?;
    match outcome {
        ScanOutcome::Completed(report) => {
            output.verbose(format_args!(
                "Changed files={} analyzed languages={:?}",
                report.changed.len(),
                report.languages
            ));
            Ok(report)
        }
        ScanOutcome::Cancelled { .. } => Err(format!("Arcana {command} cancelled")),
    }
}

// A delivery failure after CURRENT changes must not hide a committed pair.
fn publication_error(error: ArcanaError, json: bool, out: &mut dyn Write) -> String {
    if json && let Some(report) = error.publication() {
        let mut result = publication(report);
        result["delivery_error"] = error.to_string().into();
        if let Err(write) = writeln!(out, "{result}") {
            return format!("{error} (writing publication result: {write})");
        }
    }
    error.to_string()
}

pub fn publication(report: &ScanReport) -> serde_json::Value {
    serde_json::json!({
        "schema":"arcana.analysis.v1","generation":report.generation,
        "snapshot_id": report.snapshot_id, "mode":report.mode, "freshness":"current",
        "outcome":if report.mode=="existing" {"unchanged"}else{"published"},
        "changed":report.changed.len(),"languages":report.languages,
        "warnings":report.warnings,"fallback":report.fallback,"cleanup_pending":report.cleanup_pending
    })
}

pub fn watch(
    arguments: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json_diag: bool,
    stop: &WatchStop,
    output: Output,
) -> Result<(), String> {
    let WatchFlags {
        repository,
        state: state_option,
        strict,
        debounce,
        reconcile,
    } = watch_options(arguments)?;
    let (root, state) = resolve_repository(repository.as_deref(), state_option)?;
    let arcana = Arcana::open_at(&root, &state, None)
        .map_err(|error| error.to_string())?
        .with_warning_policy(strict);
    output.detail(format_args!(
        "debounce={debounce:?} reconcile={reconcile:?} adapter root={:?}",
        arcana.adapter_root()
    ));
    let mut output_error = None;
    let result = arcana.watch(
        WatchOptions {
            debounce,
            reconcile,
        },
        stop,
        |notice| {
            if output_error.is_some() {
                return;
            }
            let ready = if !stop.is_stopped()
                && !output.is_quiet()
                && matches!(
                    &notice,
                    WatchNotice::Scan {
                        source: WatchSource::Startup,
                        ..
                    }
                ) {
                writeln!(stdout, "Arcana watching {}", root.display()).and_then(|()| stdout.flush())
            } else {
                Ok(())
            };
            let written = ready.and_then(|()| {
                // A supervisor may stop reading stdout after the startup banner.
                if !json_diag {
                    if stop.is_stopped()
                        && let WatchNotice::Scan { report, .. } = &notice
                        && report.mode != "existing"
                    {
                        write_scan_report(stderr, report).map_err(std::io::Error::other)?;
                    } else {
                        write_watch_notice(stderr, notice, output.is_quiet())?;
                    }
                    stderr.flush()?;
                }
                Ok(())
            });
            if let Err(error) = written {
                output_error = Some(error);
                stop.stop();
            }
        },
    );
    if let Some(error) = output_error {
        return Err(format!("write Arcana watch output: {error}"));
    }
    result.map_err(|error| error.to_string())
}

struct WatchFlags<'a> {
    repository: Option<String>,
    state: Option<&'a str>,
    strict: bool,
    debounce: Duration,
    reconcile: Duration,
}

fn watch_options(arguments: &[String]) -> Result<WatchFlags<'_>, String> {
    let mut parser = Parser::new(arguments);
    let mut repository = None::<String>;
    let mut strict = false;
    let mut debounce = Duration::from_millis(150);
    let mut reconcile = Duration::from_secs(30);
    while let Some(argument) = parser.next() {
        match argument {
            "state" => parser.set_state()?,
            "repo" => repository = Some(parser.value("--repo")?.to_owned()),
            "fail-on-warnings" => strict = parser.boolean("--fail-on-warnings")?,
            "debounce" => debounce = parse_duration("--debounce", parser.value("--debounce")?)?,
            "reconcile" => reconcile = parse_duration("--reconcile", parser.value("--reconcile")?)?,
            _ => return Err(format!("unknown watch option {argument:?}")),
        }
    }
    parser.finish()?;

    Ok(WatchFlags {
        repository,
        state: parser.state,
        strict,
        debounce,
        reconcile,
    })
}
