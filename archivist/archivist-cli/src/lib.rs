//! Thin `scribe` CLI host over the Archivist Rust libraries.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use std::collections::{BTreeMap, BTreeSet};
use warlock_cli_support::Output;

use archivist_codemap::{
    CodemapEntry, ReverseIndex, check_workspace_coverage, verify_against_arcana,
    verify_codemap_paths_on_disk,
};
use archivist_core::filetxn::LedgerFile;
use archivist_core::{
    ArchivistError, Config, Diagnostic, FileUpdate, IgnoreMatcher, Severity, WriteOptions,
    apply_updates_with_options, scan_docs_tree, state_root, verify_no_symlink_components,
};
use archivist_links::{ReviewLedger, plan_indexes, plan_link_repairs, plan_move, validate_links};
use archivist_policy::{
    DocumentPolicy, EvalScope, ValidationCache, evaluate_document_scoped, normalize_frontmatter,
};
use archivist_search::{SearchIndex, read_lines};
use archivist_watch::{
    DaemonStatus, ReconcileScope, WatchOptions, reconcile_once_scoped, watch_loop,
};
use serde_json::{Map, Value, json};

mod cmd_codemap;
mod cmd_review;
mod cmd_setup;
mod selectors;

use cmd_codemap::cmd_codemap;
use cmd_review::cmd_review;
use cmd_setup::{cmd_config, cmd_init, cmd_new, cmd_schema};
use selectors::Selectors;

pub const DIAGNOSTIC_SCHEMA: &str = "warlock.diagnostic.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitClass {
    Findings,
    UsageError,
    StateError,
    IoError,
}

impl ExitClass {
    pub const fn exit_code(self) -> i32 {
        match self {
            Self::Findings => 1,
            Self::UsageError => 2,
            Self::StateError => 3,
            Self::IoError => 7,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Findings => "findings",
            Self::UsageError => "usage_error",
            Self::StateError => "state_error",
            Self::IoError => "io_error",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Findings => "SCRIBE_FINDINGS",
            Self::UsageError => "SCRIBE_USAGE_ERROR",
            Self::StateError => "SCRIBE_STATE_ERROR",
            Self::IoError => "SCRIBE_IO_ERROR",
        }
    }
}

pub fn run(arguments: Vec<String>, stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    run_with_cache(arguments, stdout, stderr, true)
}

/// Hosts can keep read-only check and search calls free of filesystem writes.
pub fn run_with_cache(
    arguments: Vec<String>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    persist_cache: bool,
) -> i32 {
    run_with_output(arguments, stdout, stderr, persist_cache, Output::default())
}

pub fn run_with_output(
    arguments: Vec<String>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    persist_cache: bool,
    output: Output,
) -> i32 {
    let json_diag = json_diagnostics_enabled(&arguments);
    let Some(command) = arguments.first().map(String::as_str) else {
        if json_diag {
            return emit_error(stderr, None, ExitClass::UsageError, "missing command", true);
        }
        write_usage(stderr);
        return ExitClass::UsageError.exit_code();
    };
    let tail = &arguments[1..];
    match command {
        "version" | "--version" => {
            let version = option_env!("SCRIBE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
            let _ = writeln!(stdout, "scribe {version}");
            0
        }
        "help" | "-h" | "--help" => {
            write_usage(stdout);
            0
        }
        "check" | "sync" | "mv" | "search" | "get" => dispatch_core(
            command,
            tail,
            persist_cache,
            stdout,
            stderr,
            json_diag,
            output,
        ),
        _ => dispatch_aux(command, tail, stdout, stderr, json_diag, output),
    }
}

fn dispatch_core(
    command: &str,
    tail: &[String],
    persist_cache: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json_diag: bool,
    output: Output,
) -> i32 {
    match command {
        "check" => finish(
            cmd_check(tail, stdout, persist_cache, output),
            command,
            stderr,
            json_diag,
        ),
        "sync" => finish(cmd_sync(tail, stdout, output), command, stderr, json_diag),
        "mv" => finish(cmd_mv(tail, stdout), command, stderr, json_diag),
        "search" => finish(
            cmd_search(tail, stdout, persist_cache, output),
            command,
            stderr,
            json_diag,
        ),
        _ => finish(cmd_get(tail, stdout, output), command, stderr, json_diag),
    }
}

fn dispatch_aux(
    command: &str,
    tail: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json_diag: bool,
    output: Output,
) -> i32 {
    match command {
        "codemap" => finish(
            cmd_codemap(tail, stdout, &output),
            command,
            stderr,
            json_diag,
        ),
        "review" => finish(cmd_review(tail, stdout), command, stderr, json_diag),
        "init" | "config" | "schema" | "new" => {
            dispatch_setup(command, tail, stdout, stderr, json_diag)
        }
        "demon" => finish(cmd_demon(tail, stdout), command, stderr, json_diag),
        "undo" => finish(cmd_undo(tail, stdout), command, stderr, json_diag),
        "watch" => finish(cmd_watch(tail, stdout, output), command, stderr, json_diag),
        "status" => finish(cmd_status(tail, stdout, output), command, stderr, json_diag),
        other => {
            let msg = format!("unknown command {other:?}");
            if !json_diag {
                write_usage(stderr);
            }
            emit_error(stderr, Some(other), ExitClass::UsageError, &msg, json_diag)
        }
    }
}

fn dispatch_setup(
    command: &str,
    tail: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json_diag: bool,
) -> i32 {
    match command {
        "init" => finish(cmd_init(tail, stdout), command, stderr, json_diag),
        "config" => finish(cmd_config(tail, stdout), command, stderr, json_diag),
        "schema" => finish(cmd_schema(tail, stdout), command, stderr, json_diag),
        _ => finish(cmd_new(tail, stdout), command, stderr, json_diag),
    }
}

fn finish(
    result: Result<i32, (ExitClass, String)>,
    command: &str,
    stderr: &mut dyn Write,
    json_diag: bool,
) -> i32 {
    match result {
        Ok(code) => code,
        Err((class, msg)) => emit_error(stderr, Some(command), class, &msg, json_diag),
    }
}

fn cmd_check(
    args: &[String],
    stdout: &mut dyn Write,
    persist_cache: bool,
    output: Output,
) -> Result<i32, (ExitClass, String)> {
    let mut persist_cache = persist_cache;
    let (selectors, selector_rest) = selectors::parse(args);
    let (flags, filtered) = parse_check_flags(&selector_rest)?;
    let (repo, arcana_snap, json_mode) = parse_flags(&filtered, Some(&mut persist_cache))?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
    let state = state_root(&repo);

    let scoped = selectors.any();
    let scope = eval_scope(&selectors);
    output.verbose(format_args!(
        "checking {} folders in {}",
        tree.folders.len(),
        config.docs_root
    ));
    output.detail(format_args!(
        "repo={repo:?} snapshot={arcana_snap:?} write-cache={persist_cache} selectors={selectors:?}"
    ));
    let policy = DocumentPolicy::load_from_config(&repo, &config).map_err(map_err)?;
    let mut cache = open_check_cache(&state, &policy, &config, &scope);

    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    if !scoped || selectors.wants_frontmatter() || selectors.wants_format() {
        diagnostics.extend(eval_docs(
            &repo, &tree, &config, &policy, &scope, &mut cache,
        )?);
    }
    if persist_cache {
        cache.save(&state).map_err(map_err)?;
    }
    let entries = cmd_codemap::collect_entries(&repo, &config, &tree);
    diagnostics.extend(subsystem_diagnostics(
        &repo,
        &tree,
        &config,
        &selectors,
        &flags,
        arcana_snap.as_deref(),
        &entries,
    )?);
    output.verbose(format_args!(
        "{} code references and {} diagnostics",
        entries.len(),
        diagnostics.len()
    ));
    report_check(&diagnostics, json_mode, stdout, output)
}

fn open_check_cache(
    state: &Path,
    policy: &DocumentPolicy,
    config: &Config,
    scope: &EvalScope,
) -> ValidationCache {
    let fp = format!(
        "{}|scope:{}:{}:{}",
        policy.fingerprint(config),
        scope.frontmatter as u8,
        scope.rules as u8,
        scope.drift as u8
    );
    ValidationCache::load(state, &fp)
}

fn eval_docs(
    repo: &Path,
    tree: &archivist_core::DocsTree,
    config: &Config,
    policy: &DocumentPolicy,
    scope: &EvalScope,
    cache: &mut ValidationCache,
) -> Result<Vec<Diagnostic>, (ExitClass, String)> {
    let mut diagnostics = Vec::new();
    for folder in tree.folders.values() {
        for path in &folder.direct_files {
            let rel = path.strip_prefix(repo).unwrap_or(path);
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if let Some(cached) = cache.lookup(&rel_str, path) {
                diagnostics.extend_from_slice(cached);
            } else {
                let text =
                    fs::read_to_string(path).map_err(|e| (ExitClass::IoError, e.to_string()))?;
                let file_diags = evaluate_document_scoped(rel, &text, config, policy, scope);
                cache.record(&rel_str, path, &text, file_diags.clone());
                diagnostics.extend(file_diags);
            }
        }
    }
    Ok(diagnostics)
}

#[allow(clippy::too_many_arguments)]
fn subsystem_diagnostics(
    repo: &Path,
    tree: &archivist_core::DocsTree,
    config: &Config,
    selectors: &Selectors,
    flags: &CheckFlags,
    arcana_snap: Option<&Path>,
    entries: &[CodemapEntry],
) -> Result<Vec<Diagnostic>, (ExitClass, String)> {
    let scoped = selectors.any();
    let mut diagnostics = Vec::new();
    if !scoped || selectors.wants_links() {
        diagnostics.extend(validate_links(tree).map_err(map_err)?);
    }
    diagnostics.extend(codemap_diagnostics(
        repo,
        config,
        selectors,
        flags,
        arcana_snap,
        entries,
    )?);
    if scoped {
        diagnostics.extend(staleness_diagnostics(
            repo, tree, config, selectors, entries,
        )?);
    }
    Ok(diagnostics)
}

fn codemap_diagnostics(
    repo: &Path,
    config: &Config,
    selectors: &Selectors,
    flags: &CheckFlags,
    arcana_snap: Option<&Path>,
    entries: &[CodemapEntry],
) -> Result<Vec<Diagnostic>, (ExitClass, String)> {
    let scoped = selectors.any();
    let mut diagnostics = Vec::new();
    if !scoped || selectors.wants_codemap() {
        diagnostics.extend(verify_codemap_paths_on_disk(repo, entries));
        if let Some(snap) = arcana_snap {
            diagnostics.extend(verify_against_arcana(snap, entries).map_err(map_err)?);
        }
    }
    if (flags.coverage || config.coverage.enabled)
        && (!scoped || selectors.wants_codemap() || flags.coverage)
    {
        diagnostics
            .extend(check_workspace_coverage(repo, entries, &config.coverage).map_err(map_err)?);
    }
    if let Some(ref_name) = &flags.changed_from {
        diagnostics.extend(changed_from_diagnostics(repo, ref_name, entries, config)?);
    }
    Ok(diagnostics)
}

fn staleness_diagnostics(
    repo: &Path,
    tree: &archivist_core::DocsTree,
    config: &Config,
    selectors: &Selectors,
    entries: &[CodemapEntry],
) -> Result<Vec<Diagnostic>, (ExitClass, String)> {
    let mut diagnostics = Vec::new();
    if selectors.wants_indexes() {
        let plan = plan_indexes(tree, config).map_err(map_err)?;
        diagnostics.extend(stale_warnings("INDEX_STALE", "index", &plan.updates));
    }
    if selectors.wants_reverse() {
        let updates = cmd_codemap::plan_reverse_index_updates(repo, config, entries);
        diagnostics.extend(stale_warnings(
            "REVERSE_INDEX_STALE",
            "reverse index",
            &updates,
        ));
    }
    Ok(diagnostics)
}

fn stale_warnings(code: &str, what: &str, updates: &[FileUpdate]) -> Vec<Diagnostic> {
    updates
        .iter()
        .map(|update| {
            Diagnostic::warning(
                code,
                format!("{what} {} is stale or missing", update.path.display()),
            )
            .with_location(&update.path, None)
        })
        .collect()
}

fn report_check(
    diagnostics: &[Diagnostic],
    json_mode: bool,
    stdout: &mut dyn Write,
    output: Output,
) -> Result<i32, (ExitClass, String)> {
    let has_errors = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if json_mode {
        let out = json!({
            "ok": !has_errors,
            "count": diagnostics.len(),
            "diagnostics": diagnostics,
        });
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&out).unwrap());
    } else if diagnostics.is_empty() && !output.is_quiet() {
        let _ = writeln!(stdout, "scribe check: ok (0 diagnostics)");
    } else {
        for diag in diagnostics {
            let _ = writeln!(stdout, "{diag}");
        }
    }
    Ok(if has_errors { 1 } else { 0 })
}

#[derive(Default)]
struct CheckFlags {
    changed_from: Option<String>,
    coverage: bool,
}

fn parse_check_flags(args: &[String]) -> Result<(CheckFlags, Vec<String>), (ExitClass, String)> {
    let mut flags = CheckFlags::default();
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--changed-from" => {
                i += 1;
                flags.changed_from = Some(
                    args.get(i)
                        .ok_or((
                            ExitClass::UsageError,
                            "--changed-from requires a value".into(),
                        ))?
                        .clone(),
                );
            }
            "--coverage" => flags.coverage = true,
            other => rest.push(other.to_owned()),
        }
        i += 1;
    }
    Ok((flags, rest))
}

fn eval_scope(selectors: &Selectors) -> EvalScope {
    if !selectors.any() {
        return EvalScope::all();
    }
    EvalScope {
        frontmatter: selectors.wants_frontmatter(),
        rules: selectors.wants_format(),
        drift: selectors.wants_format(),
    }
}

/// Intersects `git diff --name-only <ref>` non-doc changes against the reverse
/// index; owning docs not touched by the same diff produce `DRIFT_STALE_DOC`
/// warnings.
fn changed_from_diagnostics(
    repo: &Path,
    ref_name: &str,
    entries: &[CodemapEntry],
    config: &Config,
) -> Result<Vec<Diagnostic>, (ExitClass, String)> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["diff", "--name-only", ref_name])
        .output()
        .map_err(io_err)?;
    if !output.status.success() {
        return Err((
            ExitClass::UsageError,
            format!(
                "git diff --name-only {ref_name} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let changed: BTreeSet<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().replace('\\', "/"))
        .filter(|line| !line.is_empty())
        .collect();
    let docs_prefix = format!("{}/", config.docs_root.trim_end_matches('/'));
    let reverse = ReverseIndex::build(entries);
    let mut stale: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for path in &changed {
        if path.starts_with(&docs_prefix) || path.ends_with(".md") {
            continue;
        }
        for doc in docs_covering(&reverse, path) {
            let doc_str = doc.to_string_lossy().replace('\\', "/");
            if !changed.contains(&doc_str) {
                stale.entry(doc.clone()).or_default().push(path.clone());
            }
        }
    }
    Ok(stale
        .into_iter()
        .map(|(doc, files)| {
            Diagnostic::warning(
                "DRIFT_STALE_DOC",
                format!(
                    "owning doc was not updated for changed code path(s): {}",
                    files.join(", ")
                ),
            )
            .with_location(doc, None)
        })
        .collect())
}

fn docs_covering<'a>(reverse: &'a ReverseIndex, path: &str) -> Vec<&'a PathBuf> {
    let mut docs = reverse.docs_for_file(path);
    for (folder, set) in &reverse.by_folder {
        let folder = folder.trim_end_matches('/');
        if path == folder || path.starts_with(&format!("{folder}/")) {
            docs.extend(set.iter());
        }
    }
    docs
}

fn cmd_sync(
    args: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Result<i32, (ExitClass, String)> {
    let (selectors, selector_rest) = selectors::parse(args);
    let mut dry_run = false;
    let mut fix_frontmatter = false;
    let filtered: Vec<String> = selector_rest
        .iter()
        .filter(|a| {
            if a.as_str() == "--dry-run" {
                dry_run = true;
                false
            } else if a.as_str() == "--fix-frontmatter" {
                fix_frontmatter = true;
                false
            } else {
                true
            }
        })
        .cloned()
        .collect();
    let (repo, _, json_mode) = parse_common_flags(&filtered)?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let state = state_root(&repo);

    output.detail(format_args!(
        "state={state:?} fix-frontmatter={fix_frontmatter} selectors={selectors:?}"
    ));
    if dry_run {
        output.verbose("previewing changes without writing");
        return sync_dry_run(
            &repo,
            &config,
            &ignore,
            &selectors,
            fix_frontmatter,
            json_mode,
            stdout,
        );
    }
    output.verbose(format_args!(
        "reconciling documents in {}",
        config.docs_root
    ));
    let _lock = archivist_core::filetxn::lock_documents(&repo, &config, &state).map_err(map_err)?;
    let updates = plan_frontmatter_updates(&repo, &config, &ignore, &selectors, fix_frontmatter)?;
    let fm_fixed = apply_ledgered(
        &repo,
        &config,
        &state,
        &updates,
        "sync: normalize frontmatter",
    )?;
    drop(_lock);
    let report = reconcile_once_scoped(&repo, &config, &ignore, &state, &sync_scope(&selectors))
        .map_err(map_err)?;
    let reverse_written = sync_reverse_index(&repo, &config, &selectors).map_err(map_err)?;
    output.detail(format_args!(
        "{} items queued for review",
        report.review_queued
    ));
    report_sync(
        &report,
        fm_fixed,
        reverse_written,
        json_mode,
        stdout,
        output,
    );
    Ok(0)
}

fn sync_scope(selectors: &Selectors) -> ReconcileScope {
    if !selectors.any() {
        return ReconcileScope::all();
    }
    ReconcileScope {
        indexes: selectors.wants_indexes(),
        links: selectors.wants_links(),
        search: selectors.wants_docs() || selectors.wants_links(),
        review: selectors.wants_links(),
    }
}

fn plan_frontmatter_updates(
    repo: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
    selectors: &Selectors,
    fix_frontmatter: bool,
) -> Result<Vec<FileUpdate>, (ExitClass, String)> {
    let mut updates = Vec::new();
    if !(fix_frontmatter && config.frontmatter.enabled)
        || (selectors.any() && !selectors.wants_frontmatter())
    {
        return Ok(updates);
    }
    let tree = scan_docs_tree(repo, config, ignore).map_err(map_err)?;
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date()
        .to_string();
    for folder in tree.folders.values() {
        for path in &folder.direct_files {
            let rel = path.strip_prefix(repo).unwrap_or(path);
            let old_text =
                fs::read_to_string(path).map_err(|e| (ExitClass::IoError, e.to_string()))?;
            if let Some(new_text) =
                normalize_frontmatter(rel, &old_text, &config.frontmatter, &today)
                    .map_err(|e| (ExitClass::StateError, e))?
            {
                updates.push(FileUpdate {
                    path: path.clone(),
                    old_text: Some(old_text),
                    new_text,
                });
            }
        }
    }
    Ok(updates)
}

fn apply_ledgered(
    repo: &Path,
    config: &Config,
    state: &Path,
    updates: &[FileUpdate],
    description: &str,
) -> Result<usize, (ExitClass, String)> {
    if updates.is_empty() {
        return Ok(0);
    }
    let mut ledger = ReviewLedger::load(state).map_err(map_err)?;
    let receipts = apply_updates_with_options(
        repo,
        updates,
        &WriteOptions::from_io_config(&config.io),
        Some(state),
    )
    .map_err(map_err)?;
    ledger.record(description, updates, &receipts, config.review.undo_depth);
    ledger.save(state).map_err(map_err)?;
    Ok(receipts.len())
}

fn sync_dry_run(
    repo: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
    selectors: &Selectors,
    fix_frontmatter: bool,
    json_mode: bool,
    stdout: &mut dyn Write,
) -> Result<i32, (ExitClass, String)> {
    let updates = plan_frontmatter_updates(repo, config, ignore, selectors, fix_frontmatter)?;
    let tree = scan_docs_tree(repo, config, ignore).map_err(map_err)?;
    let scoped = selectors.any();
    let idx = if !scoped || selectors.wants_indexes() {
        plan_indexes(&tree, config).map_err(map_err)?.updates.len()
    } else {
        0
    };
    let rep = if !scoped || selectors.wants_links() {
        plan_link_repairs(&tree).map_err(map_err)?.updates.len()
    } else {
        0
    };
    let rev = if selectors.wants_reverse() {
        let entries = cmd_codemap::collect_entries(repo, config, &tree);
        cmd_codemap::plan_reverse_index_updates(repo, config, &entries).len()
    } else {
        0
    };
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "dry_run": true,
                "frontmatter_fixed": updates.len(),
                "index_updates": idx,
                "link_repairs": rep,
                "reverse_index_updates": rev,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(
            stdout,
            "dry-run: {} index update(s), {} link repair(s), {} frontmatter change(s), {} reverse-index file(s)",
            idx,
            rep,
            updates.len(),
            rev
        );
    }
    Ok(0)
}

fn report_sync(
    report: &archivist_watch::WatchCycleReport,
    fm_fixed: usize,
    reverse_written: usize,
    json_mode: bool,
    stdout: &mut dyn Write,
    output: Output,
) {
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "indexes_updated": report.indexes_updated,
                "links_repaired": report.links_repaired,
                "search_reindexed": report.search_reindexed,
                "review_queued": report.review_queued,
                "frontmatter_fixed": fm_fixed,
                "reverse_index_written": reverse_written,
                "diagnostics": report.diagnostics,
            }))
            .unwrap()
        );
    } else if !output.is_quiet() {
        let _ = writeln!(
            stdout,
            "synced: {} index(es) updated, {} link(s) repaired, {} frontmatter fixed, {} doc(s) reindexed, {} reverse-index file(s)",
            report.indexes_updated,
            report.links_repaired,
            fm_fixed,
            report.search_reindexed,
            reverse_written
        );
    }
}

/// Applies `plan_reverse_index_updates` into `[reverse_index].roots` when the
/// `--reverse` (or `--all`) selector is active. Returns files written.
fn sync_reverse_index(
    repo: &Path,
    config: &Config,
    selectors: &Selectors,
) -> Result<usize, ArchivistError> {
    if !selectors.wants_reverse() {
        return Ok(0);
    }
    let ignore = IgnoreMatcher::load(repo, &config.files.exclude_patterns)?;
    let tree = scan_docs_tree(repo, config, &ignore)?;
    let entries = cmd_codemap::collect_entries(repo, config, &tree);
    let updates = cmd_codemap::plan_reverse_index_updates(repo, config, &entries);
    if updates.is_empty() {
        return Ok(0);
    }
    let state = state_root(repo);
    let _lock = archivist_core::filetxn::lock_documents(repo, config, &state)?;
    let mut ledger = ReviewLedger::load(&state)?;
    let receipts = apply_updates_with_options(
        repo,
        &updates,
        &WriteOptions::from_io_config(&config.io),
        Some(&state),
    )?;
    ledger.record(
        "sync: render reverse index",
        &updates,
        &receipts,
        config.review.undo_depth,
    );
    ledger.save(&state)?;
    Ok(receipts.len())
}

fn cmd_mv(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
    let mut repo = std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?;
    let mut json_mode = false;
    let mut positional = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--repo requires a value".into()))?;
                repo = repo_path(v)?;
            }
            "--json" => json_mode = true,
            other if other.starts_with('-') => {
                return Err((ExitClass::UsageError, format!("unknown flag {other}")));
            }
            other => positional.push(other.to_owned()),
        }
        i += 1;
    }
    if positional.len() != 2 {
        return Err((ExitClass::UsageError, "mv requires <from> <to>".into()));
    }
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let state = state_root(&repo);
    let _lock = archivist_core::filetxn::lock_documents(&repo, &config, &state).map_err(map_err)?;
    let (ledger_file, mut ledger) = LedgerFile::open::<ReviewLedger>(&state).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
    let from =
        verify_no_symlink_components(&tree.root, &repo.join(&positional[0])).map_err(io_err)?;
    let to = repo.join(&positional[1]);
    let original = fs::read_to_string(&from).map_err(io_err)?;
    let plan = plan_move(&tree, &from, &to).map_err(map_err)?;
    let source = (from, original);
    let receipts = ledger_file
        .commit(
            &tree.root,
            &plan.updates,
            std::slice::from_ref(&source),
            &WriteOptions::from_io_config(&config.io),
            |receipts| {
                ledger.record(
                    format!("mv {} -> {}", positional[0], positional[1]),
                    &plan.updates,
                    receipts,
                    config.review.undo_depth,
                );
                ledger
                    .entries
                    .last_mut()
                    .expect("recorded move")
                    .moved_source = Some(source.clone());
                ledger
            },
        )
        .map_err(map_err)?;
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "moved": [positional[0], positional[1]],
                "files_updated": receipts.len(),
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(
            stdout,
            "moved {} -> {} ({} file(s) updated)",
            positional[0],
            positional[1],
            receipts.len()
        );
    }
    Ok(0)
}

fn cmd_search(
    args: &[String],
    stdout: &mut dyn Write,
    persist_cache: bool,
    output: Output,
) -> Result<i32, (ExitClass, String)> {
    let mut repo = std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?;
    let mut json_mode = false;
    let mut limit = 10usize;
    let mut query_parts = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--repo requires a value".into()))?;
                repo = repo_path(v)?;
            }
            "--limit" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--limit requires a value".into()))?;
                limit = v
                    .parse()
                    .map_err(|_| (ExitClass::UsageError, "invalid --limit".into()))?;
            }
            "--json" => json_mode = true,
            other if other.starts_with('-') => {
                return Err((ExitClass::UsageError, format!("unknown flag {other}")));
            }
            other => query_parts.push(other),
        }
        i += 1;
    }
    let query = query_parts.join(" ");
    if query.trim().is_empty() {
        return Err((ExitClass::UsageError, "search requires a query".into()));
    }
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let state = state_root(&repo);
    let mut index = SearchIndex::load(&state);
    let stats = index.refresh(&repo, &config, &ignore).map_err(map_err)?;
    output.verbose(format_args!(
        "refreshed {} documents, removed {}",
        stats.reindexed, stats.removed
    ));
    output.detail(format_args!(
        "state={state:?} write-cache={persist_cache} limit={limit}"
    ));
    if persist_cache && (stats.reindexed > 0 || stats.removed > 0) {
        index.save(&state).map_err(map_err)?;
    }
    let hits = index.search(&query, limit);
    if json_mode {
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&hits).unwrap());
    } else {
        for hit in &hits {
            let _ = writeln!(
                stdout,
                "{}:{} [{}] {} — {}",
                hit.path, hit.line, hit.title, hit.heading, hit.snippet
            );
        }
    }
    Ok(0)
}

fn cmd_get(
    args: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Result<i32, (ExitClass, String)> {
    let mut repo = std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?;
    let mut json_mode = false;
    let mut from_line = 1usize;
    let mut count = 40usize;
    let mut target = None::<String>;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--repo requires a value".into()))?;
                repo = repo_path(v)?;
            }
            "--from" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--from requires a value".into()))?;
                from_line = v
                    .parse()
                    .map_err(|_| (ExitClass::UsageError, "invalid --from".into()))?;
            }
            "-l" | "--lines" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--lines requires a value".into()))?;
                count = v
                    .parse()
                    .map_err(|_| (ExitClass::UsageError, "invalid --lines".into()))?;
            }
            "--json" => json_mode = true,
            other if other.starts_with('-') => {
                return Err((ExitClass::UsageError, format!("unknown flag {other}")));
            }
            other if target.is_none() => target = Some(other.to_owned()),
            other => {
                return Err((
                    ExitClass::UsageError,
                    format!("unexpected argument {other:?}"),
                ));
            }
        }
        i += 1;
    }
    let Some(rel) = target else {
        return Err((ExitClass::UsageError, "get requires a file path".into()));
    };
    if from_line == 0 {
        return Err((ExitClass::UsageError, "--from must be positive".into()));
    }
    let slice = read_lines(&repo, Path::new(&rel), from_line, count).map_err(map_err)?;
    output.detail(format_args!(
        "read {} lines from line {} in {rel:?}",
        slice.lines.len(),
        slice.from_line
    ));
    if json_mode {
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&slice).unwrap());
    } else {
        for (offset, line) in slice.lines.iter().enumerate() {
            let _ = writeln!(stdout, "{}: {line}", slice.from_line + offset);
        }
    }
    Ok(0)
}

fn cmd_demon(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err((
            ExitClass::UsageError,
            "demon requires a subcommand: status | stop".into(),
        ));
    };
    let (repo, _, json_mode) = parse_common_flags(&args[1..])?;
    let state = state_root(&repo);
    match sub {
        "status" => {
            let status = DaemonStatus::load(&state).map_err(map_err)?;
            if json_mode {
                let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&status).unwrap());
            } else if let Some(s) = status {
                let _ = writeln!(
                    stdout,
                    "demon: pid={} running={} cycles={}",
                    s.pid, s.running, s.cycles
                );
            } else {
                let _ = writeln!(stdout, "demon: not running");
            }
            Ok(0)
        }
        "stop" => {
            if let Some(mut s) = DaemonStatus::load(&state).map_err(map_err)? {
                s.running = false;
                s.save(&state).map_err(map_err)?;
            }
            if json_mode {
                let _ = writeln!(stdout, "{{\"stopped\":true}}");
            } else {
                let _ = writeln!(stdout, "demon: stop requested");
            }
            Ok(0)
        }
        other => Err((
            ExitClass::UsageError,
            format!("unknown demon subcommand {other:?}"),
        )),
    }
}

fn cmd_undo(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
    let (repo, _, json_mode) = parse_common_flags(args)?;
    let state = state_root(&repo);
    let (cfg, _) = Config::load(&repo).map_err(map_err)?;
    let docs = verify_no_symlink_components(&repo, Path::new(&cfg.docs_root)).map_err(io_err)?;
    let _lock = archivist_core::filetxn::lock_documents(&repo, &cfg, &state).map_err(map_err)?;
    let undone = ReviewLedger::undo_saved(&docs, &state, &WriteOptions::from_io_config(&cfg.io))
        .map_err(map_err)?;
    if json_mode {
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&undone).unwrap());
    } else if let Some(entry) = undone {
        let _ = writeln!(stdout, "undid {} ({})", entry.id, entry.description);
    } else {
        let _ = writeln!(stdout, "nothing to undo");
    }
    Ok(0)
}

fn cmd_watch(
    args: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Result<i32, (ExitClass, String)> {
    let mut repo = std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?;
    let mut once = false;
    let mut poll_ms = 500u64;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--repo requires a value".into()))?;
                repo = repo_path(v)?;
            }
            "--once" => once = true,
            "--debounce" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--debounce requires a value".into()))?;
                poll_ms = v
                    .parse()
                    .map_err(|_| (ExitClass::UsageError, "invalid --debounce".into()))?;
            }
            other => return Err((ExitClass::UsageError, format!("unknown flag {other}"))),
        }
        i += 1;
    }
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let state = state_root(&repo);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_handler = Arc::clone(&stop);
    if !once {
        ctrlc::set_handler(move || stop_handler.store(true, Ordering::Relaxed))
            .map_err(|err| (ExitClass::IoError, err.to_string()))?;
    }

    output.detail(format_args!(
        "state={state:?} interval={poll_ms}ms once={once}"
    ));
    let opts = WatchOptions {
        poll_interval: Duration::from_millis(poll_ms),
        max_cycles: once.then_some(1),
    };
    watch_loop(&repo, &config, &ignore, &state, &opts, stop, |report| {
        write_cycle(report, stdout, &output);
    })
    .map_err(map_err)?;
    Ok(0)
}

fn write_cycle(
    report: &archivist_watch::WatchCycleReport,
    stdout: &mut dyn Write,
    output: &Output,
) {
    if !output.is_quiet() || !report.diagnostics.is_empty() {
        let _ = writeln!(
            stdout,
            "watch cycle: {} index(es), {} repair(s), {} reindexed, {} diagnostic(s)",
            report.indexes_updated,
            report.links_repaired,
            report.search_reindexed,
            report.diagnostics.len()
        );
    }
}

fn cmd_status(
    args: &[String],
    stdout: &mut dyn Write,
    output: Output,
) -> Result<i32, (ExitClass, String)> {
    let (repo, _, json_mode) = parse_common_flags(args)?;
    let (config, cfg_path) = Config::load(&repo).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
    let state = state_root(&repo);
    let index = SearchIndex::load(&state);
    let ledger = ReviewLedger::load(&state).map_err(map_err)?;

    output.detail(format_args!("config={cfg_path:?} state={state:?}"));
    let file_count: usize = tree
        .folders
        .values()
        .map(|f| f.direct_files.len() + f.stub_files.len())
        .sum();
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "docs_root": config.docs_root,
                "config_file": cfg_path,
                "state_root": state,
                "folders": tree.folders.len(),
                "files": file_count,
                "indexed_search_docs": index.documents.len(),
                "undo_entries": ledger.entries.len(),
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(stdout, "docs_root: {}", config.docs_root);
        let _ = writeln!(stdout, "state_root: {}", state.display());
        let _ = writeln!(
            stdout,
            "folders: {}  files: {}",
            tree.folders.len(),
            file_count
        );
        let _ = writeln!(
            stdout,
            "search_docs: {}  undo_entries: {}",
            index.documents.len(),
            ledger.entries.len()
        );
    }
    Ok(0)
}

fn io_err(err: std::io::Error) -> (ExitClass, String) {
    (ExitClass::IoError, err.to_string())
}

fn repo_path(raw: &str) -> Result<PathBuf, (ExitClass, String)> {
    let path = archivist_core::clean_path(&std::path::absolute(raw).map_err(io_err)?);
    if !path.is_dir() {
        return Err((
            ExitClass::UsageError,
            format!("expected repository directory: {raw}"),
        ));
    }
    Ok(path)
}

type CommonFlags = (PathBuf, Option<PathBuf>, bool);

fn parse_common_flags(args: &[String]) -> Result<CommonFlags, (ExitClass, String)> {
    parse_flags(args, None)
}

fn parse_flags(
    args: &[String],
    mut persist_cache: Option<&mut bool>,
) -> Result<CommonFlags, (ExitClass, String)> {
    let mut repo = std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?;
    let mut arcana = None;
    let mut json_mode = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--repo requires a value".into()))?;
                repo = repo_path(v)?;
            }
            "--arcana" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or((ExitClass::UsageError, "--arcana requires a value".into()))?;
                arcana = Some(PathBuf::from(v));
            }
            "--no-write-cache" => {
                let persist = persist_cache.as_deref_mut().ok_or_else(|| {
                    (
                        ExitClass::UsageError,
                        "--no-write-cache requires check".into(),
                    )
                })?;
                *persist = false;
            }
            "--json" => json_mode = true,
            other => return Err((ExitClass::UsageError, format!("unknown flag {other}"))),
        }
        i += 1;
    }
    Ok((repo, arcana, json_mode))
}

fn map_err(err: ArchivistError) -> (ExitClass, String) {
    match err {
        ArchivistError::InvalidConfig(m) => (ExitClass::StateError, m),
        ArchivistError::Conflict(m) | ArchivistError::UnsafePath(m) => (ExitClass::StateError, m),
        ArchivistError::Io(e) => (ExitClass::IoError, e.to_string()),
    }
}

pub fn json_diagnostics_enabled(arguments: &[String]) -> bool {
    std::env::var("WARLOCK_DIAGNOSTIC_FORMAT")
        .map(|v| v.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
        || arguments
            .iter()
            .any(|a| a == "--json" || a == "--format=json")
}

pub fn emit_error(
    stderr: &mut dyn Write,
    command: Option<&str>,
    class: ExitClass,
    message: &str,
    json_mode: bool,
) -> i32 {
    if json_mode {
        let mut obj = Map::new();
        obj.insert("schema".into(), json!(DIAGNOSTIC_SCHEMA));
        obj.insert("tool".into(), json!("scribe"));
        if let Some(cmd) = command {
            obj.insert("command".into(), json!(cmd));
        }
        obj.insert("code".into(), json!(class.code()));
        obj.insert("exit_class".into(), json!(class.as_str()));
        obj.insert("exit_code".into(), json!(class.exit_code()));
        obj.insert("message".into(), json!(message));
        if let Ok(encoded) = serde_json::to_string(&Value::Object(obj)) {
            let _ = writeln!(stderr, "{encoded}");
            return class.exit_code();
        }
    }
    let _ = writeln!(stderr, "scribe: {message}");
    class.exit_code()
}

fn write_usage(out: &mut dyn Write) {
    let _ = writeln!(
        out,
        "Usage: scribe <init|new|check|sync|mv|search|get|codemap|review|config|schema|demon|undo|watch|status|version|help> [options]\n       scribe init [--repo <path>] [--docs-root <dir>] [--force] [--json]\n       scribe new [--repo <path>] [--force] <document_type> <path>\n       scribe check [--repo <path>] [--arcana <snapshot>] [--changed-from <ref>] [--coverage] [--all|--docs|--frontmatter|--format|--links|--indexes|--reverse] [--json] [--no-write-cache]\n       scribe sync [--repo <path>] [--dry-run] [--fix-frontmatter] [selectors] [--json]\n       scribe codemap <inspect|check|fix|verify|recommend|reverse-index> [options]\n       scribe review <list|clear|decline|declined|reconsider|select> [options]"
    );
}
