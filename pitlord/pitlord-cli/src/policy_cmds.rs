use std::collections::BTreeSet;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use warlock_cli_support::Output;

use pitlord_arcana::{RepositoryGraphSource, resolve_snapshot};
use pitlord_core::{GraphSource, LoadOptions, PitlordError};
use pitlord_policy::checker::CheckRequest;
use pitlord_policy::{AreaAnalysisOptions, Document};

use crate::args::{
    ParsedArgs, parse_go_duration, resolve_format, split_comma_list, validate_format,
};

pub fn run_validate(
    args: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Result<u8, PitlordError> {
    let parsed = ParsedArgs::parse("validate", args)?;
    let policy = parsed.opt_non_empty("policy");
    let baseline = parsed.opt_non_empty("baseline");
    let manifest = parsed.opt_non_empty("homunculus-manifest");
    let mutation = parsed.opt_non_empty("homunculus-mutation");

    let count = [policy, baseline, manifest, mutation]
        .into_iter()
        .flatten()
        .count();
    if count != 1 {
        return Err(PitlordError::invalid(
            "exactly one of --policy, --baseline, --homunculus-manifest, or --homunculus-mutation is required",
        ));
    }
    let json = resolve_format(&parsed)? == "json";
    output.detail(format_args!(
        "input={:?}",
        policy.or(baseline).or(manifest).or(mutation)
    ));
    let mut sink = std::io::sink();
    let stdout: &mut dyn Write = if output.is_quiet() && !json {
        &mut sink
    } else {
        stdout
    };

    if let Some(path) = policy {
        validate_policy(path, json, stdout)?;
    } else if let Some(path) = baseline {
        validate_baseline(path, json, stdout)?;
    } else if let Some(path) = manifest {
        validate_homunculus_manifest(path, json, stdout)?;
    } else if let Some(path) = mutation {
        validate_homunculus_mutation(path, json, stdout)?;
    }
    stdout.flush()?;
    Ok(0)
}

fn validate_policy(path: &str, json: bool, stdout: &mut dyn Write) -> Result<(), PitlordError> {
    let doc = pitlord_policy::load(Path::new(path))?;
    if json {
        write_pretty_stdout(stdout, |w| {
            serde_json::to_writer_pretty(
                w,
                &serde_json::json!({
                    "valid": true,
                    "kind": "policy",
                    "areas": doc.areas.len(),
                    "rules": doc.rules.len(),
                }),
            )
        })?;
    } else {
        writeln!(
            stdout,
            "policy valid: {} area(s), {} rule(s)",
            doc.areas.len(),
            doc.rules.len()
        )?;
    }
    Ok(())
}

fn validate_baseline(path: &str, json: bool, stdout: &mut dyn Write) -> Result<(), PitlordError> {
    let doc = pitlord_policy::baseline::load(Path::new(path))?;
    if json {
        write_pretty_stdout(stdout, |w| {
            serde_json::to_writer_pretty(
                w,
                &serde_json::json!({
                    "valid": true,
                    "kind": "baseline",
                    "entries": doc.entries.len(),
                }),
            )
        })?;
    } else {
        writeln!(
            stdout,
            "baseline valid: {} entry/entries",
            doc.entries.len()
        )?;
    }
    Ok(())
}

fn validate_homunculus_manifest(
    path: &str,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), PitlordError> {
    let (doc, expected) = pitlord_policy::from_homunculus(Path::new(path))?;
    if json {
        write_pretty_stdout(stdout, |w| {
            serde_json::to_writer_pretty(
                w,
                &serde_json::json!({
                    "valid": true,
                    "kind": "homunculus-manifest",
                    "areas": doc.areas.len(),
                    "rules": doc.rules.len(),
                    "expected_diagnostics": expected.len(),
                }),
            )
        })?;
    } else {
        writeln!(
            stdout,
            "homunculus manifest valid: {} area(s), {} rule(s), {} expected diagnostic(s)",
            doc.areas.len(),
            doc.rules.len(),
            expected.len()
        )?;
    }
    Ok(())
}

fn validate_homunculus_mutation(
    path: &str,
    json: bool,
    stdout: &mut dyn Write,
) -> Result<(), PitlordError> {
    let m = pitlord_calibrate::load_mutation_manifest(Path::new(path))?;
    if json {
        write_pretty_stdout(stdout, |w| {
            serde_json::to_writer_pretty(
                w,
                &serde_json::json!({
                    "valid": true,
                    "kind": "homunculus-mutation",
                    "added": m.expected_added_relationships.len(),
                    "removed": m.expected_removed_relationships.len(),
                }),
            )
        })?;
    } else {
        writeln!(
            stdout,
            "homunculus mutation valid: {} added, {} removed",
            m.expected_added_relationships.len(),
            m.expected_removed_relationships.len()
        )?;
    }
    Ok(())
}

pub fn run_schema(
    args: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Result<u8, PitlordError> {
    let parsed = ParsedArgs::parse("schema", args)?;
    let kind = parsed.get_or("kind", "policy");
    let bytes = pitlord_policy::schema_bytes(&kind)?;
    output.detail(format_args!(
        "embedded {kind} schema, {} bytes",
        bytes.len()
    ));
    stdout.write_all(bytes)?;
    if bytes.last() != Some(&b'\n') {
        stdout.write_all(b"\n")?;
    }
    stdout.flush()?;
    Ok(0)
}

pub fn run_check(
    args: &[String],
    stdout: &mut dyn Write,
    version: &str,
    output: Output,
) -> Result<u8, PitlordError> {
    let parsed = ParsedArgs::parse("check", args)?;
    let repo = parsed.get_or("repo", ".");
    let snapshot = parsed.opt_non_empty("snapshot").map(PathBuf::from);
    let policy = parsed.opt_non_empty("policy").map(PathBuf::from);
    let manifest = parsed
        .opt_non_empty("homunculus-manifest")
        .map(PathBuf::from);
    let baseline = parsed.opt_non_empty("baseline").map(PathBuf::from);
    let format = resolve_format(&parsed)?;
    let _arcana = parsed.opt_non_empty("arcana");
    let _timeout = parse_go_duration(&parsed.get_or("timeout", "2m"))?;

    validate_format(&format, &["text", "json", "sarif"])?;
    if policy.is_some() == manifest.is_some() {
        return Err(PitlordError::invalid(
            "exactly one of --policy or --homunculus-manifest is required",
        ));
    }

    let tighten = !parsed.flag_bool("no-tighten");
    output.verbose(format_args!(
        "evaluating rules with policy tightening={tighten}"
    ));
    output.detail(format_args!(
        "repo={repo:?} policy={policy:?} manifest={manifest:?} snapshot={snapshot:?}"
    ));
    let source = RepositoryGraphSource::new();
    let mut result = pitlord_policy::checker::run_with_options(
        &CheckRequest {
            repository: PathBuf::from(&repo),
            snapshot,
            policy_path: policy,
            homunculus_manifest: manifest,
        },
        &source,
        tighten,
        parsed.flag_bool("verify-current"),
    )?;

    if let Some(baseline_path) = baseline {
        output.verbose(format_args!(
            "applying baseline to {} findings",
            result.report.diagnostics.len()
        ));
        output.detail(format_args!(
            "baseline={baseline_path:?} ratchet={}",
            parsed.flag_bool("ratchet")
        ));
        let mut baseline_doc = pitlord_policy::baseline::load(&baseline_path)?;
        let raw_diagnostics = result.report.diagnostics.clone();
        let (filtered, suppressed) =
            pitlord_policy::baseline::apply(&baseline_doc, &raw_diagnostics);
        result.report.diagnostics = filtered;
        result.report.summary = pitlord_policy::build_summary(
            &result.document,
            &result.graph,
            &result.report.diagnostics,
        );
        result.report.summary.suppressed_evidence = suppressed;
        if let Some(exp) = &result.report.expectation {
            result.report.expectation = pitlord_policy::compare_expectation(
                Some(&exp.expected_ids),
                &result.report.diagnostics,
            );
        }
        if parsed.flag_bool("ratchet")
            && result.report.diagnostics.is_empty()
            && pitlord_policy::baseline::tighten(&mut baseline_doc, &raw_diagnostics) > 0
        {
            pitlord_policy::baseline::write(&baseline_path, &baseline_doc)?;
        }
    }

    output.verbose(format_args!(
        "{} remaining findings",
        result.report.diagnostics.len()
    ));
    write_check_report(&format, stdout, &result.report, version)?;

    let blocked = !result.report.diagnostics.is_empty()
        || result
            .report
            .expectation
            .as_ref()
            .is_some_and(|exp| !exp.matched);
    Ok(u8::from(blocked))
}

pub fn run_baseline(args: &[String], stdout: &mut dyn Write) -> Result<u8, PitlordError> {
    let parsed = ParsedArgs::parse("baseline", args)?;
    let repo = parsed.get_or("repo", ".");
    let snapshot = parsed.opt_non_empty("snapshot").map(PathBuf::from);
    let policy = parsed.opt_non_empty("policy").map(PathBuf::from);
    let manifest = parsed
        .opt_non_empty("homunculus-manifest")
        .map(PathBuf::from);
    let output = parsed.opt_non_empty("output");
    let _arcana = parsed.opt_non_empty("arcana");
    let _timeout = parse_go_duration(&parsed.get_or("timeout", "2m"))?;
    // Baseline output is always JSON; resolve_format only rejects
    // conflicting --json/--format combinations.
    let _format = resolve_format(&parsed)?;

    if policy.is_some() == manifest.is_some() {
        return Err(PitlordError::invalid(
            "exactly one of --policy or --homunculus-manifest is required",
        ));
    }

    let source = RepositoryGraphSource::new();
    let result = pitlord_policy::checker::run_with_tightening(
        &CheckRequest {
            repository: PathBuf::from(&repo),
            snapshot,
            policy_path: policy,
            homunculus_manifest: manifest,
        },
        &source,
        false,
    )?;

    let baseline_doc = pitlord_policy::baseline::build(&result.report.diagnostics);
    match output {
        Some(path) if path != "-" => {
            let out_path = Path::new(path);
            pitlord_policy::baseline::write(out_path, &baseline_doc)?;
            let abs = std::path::absolute(out_path)?;
            writeln!(stdout, "{}", abs.display())?;
            stdout.flush()?;
        }
        _ => write_pretty_stdout(stdout, |w| serde_json::to_writer_pretty(w, &baseline_doc))?,
    }
    Ok(0)
}

pub fn run_diff(
    args: &[String],
    stdout: &mut dyn Write,
    version: &str,
) -> Result<u8, PitlordError> {
    let parsed = ParsedArgs::parse("diff", args)?;
    let before_raw = parsed.opt_non_empty("before-snapshot");
    let repo = parsed.get_or("repo", ".");
    let after_raw = parsed
        .opt_non_empty("after-snapshot")
        .or_else(|| parsed.opt_non_empty("snapshot"));
    let policy_raw = parsed.opt_non_empty("policy");
    let format = resolve_format(&parsed)?;
    let full = parsed.flag_bool("full");
    let _arcana = parsed.opt_non_empty("arcana");
    let _timeout = parse_go_duration(&parsed.get_or("timeout", "2m"))?;

    validate_format(&format, &["text", "json", "sarif"])?;
    let (Some(before_path), Some(policy_path)) = (before_raw, policy_raw) else {
        return Err(PitlordError::invalid(
            "--before-snapshot and --policy are required",
        ));
    };

    let doc: Document = pitlord_policy::load(Path::new(policy_path))?;
    if doc
        .rules
        .iter()
        .any(|rule| rule.rule_type == pitlord_policy::RULE_MAX_CYCLOMATIC_COMPLEXITY)
    {
        return Err(PitlordError::invalid(
            "complexity uses live source text. Run pitlord check --no-tighten in each checkout to compare revisions.",
        ));
    }
    let repo_path = Path::new(&repo);
    let before_snap = resolve_snapshot(repo_path, Some(Path::new(before_path)))?;
    let after_snap = resolve_snapshot(repo_path, after_raw.map(Path::new))?;
    let before_label = before_snap.display().to_string();
    let after_label = after_snap.display().to_string();

    let scoped_doc = if full {
        Some(doc)
    } else {
        let digest_source = RepositoryGraphSource::new();
        match (
            digest_source.load_file_digests(&before_snap)?,
            digest_source.load_file_digests(&after_snap)?,
        ) {
            (Some(before_digests), Some(after_digests)) => {
                let changed = pitlord_policy::snapshotdiff::changed_files_between(
                    &before_digests,
                    &after_digests,
                );
                pitlord_policy::snapshotdiff::plan_scoped_document(&doc, &changed)
            }
            _ => Some(doc),
        }
    };

    let diff = if let Some(eval_doc) = scoped_doc {
        // P5: Evaluate before and after snapshots concurrently using separate
        // RepositoryGraphSource instances (RepositoryQuerySnapshot is !Sync).
        let (before_join, after_join) = std::thread::scope(|scope| {
            let before_handle = scope.spawn(|| {
                let source = RepositoryGraphSource::new();
                pitlord_policy::checker::evaluate(
                    eval_doc.clone(),
                    policy_path,
                    repo_path,
                    &before_snap,
                    &source,
                )
            });
            let after_handle = scope.spawn(|| {
                let source = RepositoryGraphSource::new();
                pitlord_policy::checker::evaluate(
                    eval_doc.clone(),
                    policy_path,
                    repo_path,
                    &after_snap,
                    &source,
                )
            });
            (before_handle.join(), after_handle.join())
        });

        let before_res = before_join
            .map_err(|_| PitlordError::process("before-snapshot evaluation thread panicked"))??;
        let after_res = after_join
            .map_err(|_| PitlordError::process("after-snapshot evaluation thread panicked"))??;

        pitlord_policy::snapshotdiff::compare(
            policy_path,
            &before_label,
            &after_label,
            &before_res.report.diagnostics,
            &after_res.report.diagnostics,
        )
    } else {
        pitlord_policy::snapshotdiff::compare(policy_path, &before_label, &after_label, &[], &[])
    };

    write_diff_report(&format, stdout, &diff, version)?;

    Ok(u8::from(!diff.introduced.is_empty()))
}

pub fn run_analyze(args: &[String], stdout: &mut dyn Write) -> Result<u8, PitlordError> {
    let parsed = ParsedArgs::parse("analyze", args)?;
    let repo = parsed.get_or("repo", ".");
    let explicit_snap = parsed.opt_non_empty("snapshot").map(Path::new);
    let policy_raw = parsed.opt_non_empty("policy");
    let scope_raw = parsed.get_or("scope", ".");
    let scope_exclude_raw = parsed.get_or("scope-exclude", "");
    let ownership_kinds_raw = parsed.get_or("ownership-kinds", "file");
    let relations_raw = parsed.get_or("relations", "");
    let example_limit = parsed.positive_usize("example-limit", 20)?;
    let format = resolve_format(&parsed)?;
    let _arcana = parsed.opt_non_empty("arcana");
    let _timeout = parse_go_duration(&parsed.get_or("timeout", "4m"))?;

    validate_format(&format, &["text", "json", "dot"])?;
    let Some(policy_path) = policy_raw else {
        return Err(PitlordError::invalid("--policy is required"));
    };

    let doc = pitlord_policy::load(Path::new(policy_path))?;
    if doc.areas.is_empty() {
        return Err(PitlordError::invalid(
            "policy must declare at least one area for analysis",
        ));
    }

    let snapshot = resolve_snapshot(Path::new(&repo), explicit_snap)?;
    let mut scope_paths = split_comma_list(&scope_raw);
    if scope_paths.is_empty() {
        scope_paths.push(".".to_owned());
    }
    let area_paths = pitlord_policy::area_paths(&doc);
    let source_prefixes: Vec<String> = scope_paths
        .iter()
        .chain(area_paths.iter())
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let source = RepositoryGraphSource::new();
    let graph = source.load_graph_with_options(
        &snapshot,
        &LoadOptions {
            source_prefixes,
            outgoing_prefixes: area_paths,
            ..LoadOptions::default()
        },
    )?;

    let analysis = pitlord_policy::analyze_areas(
        &doc,
        &graph,
        &AreaAnalysisOptions {
            scope_paths,
            scope_exclude_paths: split_comma_list(&scope_exclude_raw),
            ownership_kinds: split_comma_list(&ownership_kinds_raw),
            relations: split_comma_list(&relations_raw),
            example_limit,
        },
    );

    write_area_analysis(&format, stdout, &analysis)?;
    Ok(0)
}

pub fn run_generate(args: &[String], stdout: &mut dyn Write) -> Result<u8, PitlordError> {
    let parsed = ParsedArgs::parse("generate", args)?;
    let manifest_raw = parsed.opt_non_empty("homunculus-manifest");
    let output = parsed.opt_non_empty("output");

    let Some(manifest_path) = manifest_raw else {
        return Err(PitlordError::invalid("--homunculus-manifest is required"));
    };

    let (mut doc, _expected) = pitlord_policy::from_homunculus(Path::new(manifest_path))?;
    match output {
        Some(path) if path != "-" => {
            let out_path = Path::new(path);
            pitlord_policy::write(out_path, &doc)?;
            let abs = std::path::absolute(out_path)?;
            writeln!(stdout, "{}", abs.display())?;
            stdout.flush()?;
        }
        _ => {
            doc.normalize_and_validate()?;
            write_pretty_stdout(stdout, |w| serde_json::to_writer_pretty(w, &doc))?;
        }
    }
    Ok(0)
}

fn write_check_report(
    format: &str,
    stdout: &mut dyn Write,
    report: &pitlord_policy::Report,
    version: &str,
) -> Result<(), PitlordError> {
    match format {
        "text" => pitlord_report::write_check_text(&mut *stdout, report)?,
        "json" => pitlord_report::write_check_json(&mut *stdout, report)?,
        "sarif" => pitlord_report::write_check_sarif(&mut *stdout, report, version)?,
        _ => unreachable!(),
    }
    Ok(())
}

fn write_diff_report(
    format: &str,
    stdout: &mut dyn Write,
    diff: &pitlord_policy::snapshotdiff::DiffResult,
    version: &str,
) -> Result<(), PitlordError> {
    match format {
        "text" => pitlord_report::write_diff_text(&mut *stdout, diff)?,
        "json" => pitlord_report::write_diff_json(&mut *stdout, diff)?,
        "sarif" => pitlord_report::write_diff_sarif(&mut *stdout, diff, version)?,
        _ => unreachable!(),
    }
    Ok(())
}

fn write_area_analysis(
    format: &str,
    stdout: &mut dyn Write,
    analysis: &pitlord_policy::AreaAnalysis,
) -> Result<(), PitlordError> {
    match format {
        "text" => pitlord_report::write_area_analysis_text(&mut *stdout, analysis)?,
        "json" => pitlord_report::write_area_analysis_json(&mut *stdout, analysis)?,
        "dot" => pitlord_report::write_area_analysis_dot(&mut *stdout, analysis)?,
        _ => unreachable!(),
    }
    Ok(())
}

fn write_pretty_stdout(
    stdout: &mut dyn Write,
    encode: impl FnOnce(&mut BufWriter<&mut dyn Write>) -> serde_json::Result<()>,
) -> Result<(), PitlordError> {
    let mut buf = BufWriter::with_capacity(64 * 1024, stdout);
    encode(&mut buf)?;
    buf.write_all(b"\n")?;
    buf.flush()?;
    Ok(())
}
