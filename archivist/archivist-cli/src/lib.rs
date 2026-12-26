//! Thin `scribe` CLI host over the Archivist Rust libraries.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use archivist_codemap::{
    ReverseIndex, extract_codemap_entries, recommend_codemap_targets, verify_against_arcana,
};
use archivist_core::filetxn::LedgerFile;
use archivist_core::{
    ArchivistError, Config, Diagnostic, FileUpdate, IgnoreMatcher, Severity, StateLock,
    WriteOptions, apply_updates_with_options, scan_docs_tree, state_root,
    verify_no_symlink_components,
};
use archivist_links::{
    ReviewLedger, ReviewQueue, plan_indexes, plan_link_repairs, plan_move, validate_links,
};
use archivist_policy::{DocumentPolicy, ValidationCache, evaluate_document, normalize_frontmatter};
use archivist_search::{SearchIndex, read_lines};
use archivist_watch::{DaemonStatus, WatchOptions, reconcile_once, watch_loop};
use serde_json::{Map, Value, json};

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
        "check" => finish(
            cmd_check(tail, stdout, persist_cache),
            command,
            stderr,
            json_diag,
        ),
        "sync" => finish(cmd_sync(tail, stdout), command, stderr, json_diag),
        "mv" => finish(cmd_mv(tail, stdout), command, stderr, json_diag),
        "search" => finish(
            cmd_search(tail, stdout, persist_cache),
            command,
            stderr,
            json_diag,
        ),
        "get" => finish(cmd_get(tail, stdout), command, stderr, json_diag),
        "codemap" => finish(cmd_codemap(tail, stdout), command, stderr, json_diag),
        "review" => finish(cmd_review(tail, stdout), command, stderr, json_diag),
        "demon" => finish(cmd_demon(tail, stdout), command, stderr, json_diag),
        "undo" => finish(cmd_undo(tail, stdout), command, stderr, json_diag),
        "watch" => finish(cmd_watch(tail, stdout), command, stderr, json_diag),
        "status" => finish(cmd_status(tail, stdout), command, stderr, json_diag),
        other => {
            let msg = format!("unknown command {other:?}");
            if !json_diag {
                write_usage(stderr);
            }
            emit_error(stderr, Some(other), ExitClass::UsageError, &msg, json_diag)
        }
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
) -> Result<i32, (ExitClass, String)> {
    let mut persist_cache = persist_cache;
    let (repo, arcana_snap, json_mode) = parse_flags(args, Some(&mut persist_cache))?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
    let state = state_root(&repo);

    let policy = DocumentPolicy::load_from_config(&repo, &config).map_err(map_err)?;
    let fp = policy.fingerprint(&config);
    let mut cache = ValidationCache::load(&state, &fp);

    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut codemap_entries = Vec::new();
    for folder in tree.folders.values() {
        for path in &folder.direct_files {
            let rel = path.strip_prefix(&repo).unwrap_or(path);
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if let Some(cached) = cache.lookup(&rel_str, path) {
                diagnostics.extend_from_slice(cached);
            } else {
                let text =
                    fs::read_to_string(path).map_err(|e| (ExitClass::IoError, e.to_string()))?;
                let file_diags = evaluate_document(rel, &text, &config, &policy);
                cache.record(&rel_str, path, &text, file_diags.clone());
                diagnostics.extend(file_diags);
            }
            if arcana_snap.is_some()
                && let Ok(text) = fs::read_to_string(path)
            {
                codemap_entries.extend(extract_codemap_entries(rel, &text, &config.codemap));
            }
        }
    }
    if persist_cache {
        cache.save(&state).map_err(map_err)?;
    }
    diagnostics.extend(validate_links(&tree).map_err(map_err)?);
    if let Some(snap) = arcana_snap {
        diagnostics.extend(verify_against_arcana(&snap, &codemap_entries).map_err(map_err)?);
    }

    let has_errors = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if json_mode {
        let out = json!({
            "ok": !has_errors,
            "count": diagnostics.len(),
            "diagnostics": diagnostics,
        });
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&out).unwrap());
    } else if diagnostics.is_empty() {
        let _ = writeln!(stdout, "scribe check: ok (0 diagnostics)");
    } else {
        for diag in &diagnostics {
            let _ = writeln!(stdout, "{diag}");
        }
    }
    Ok(if has_errors { 1 } else { 0 })
}

fn cmd_sync(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
    let mut dry_run = false;
    let mut fix_frontmatter = false;
    let filtered: Vec<String> = args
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

    let _lock = if dry_run {
        None
    } else {
        Some(archivist_core::filetxn::lock_documents(&repo, &config, &state).map_err(map_err)?)
    };
    let mut updates = Vec::new();
    if fix_frontmatter && config.frontmatter.enabled {
        let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
        let today = jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .to_string();
        for folder in tree.folders.values() {
            for path in &folder.direct_files {
                let rel = path.strip_prefix(&repo).unwrap_or(path);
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
    }
    if dry_run {
        let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
        let idx = plan_indexes(&tree, &config).map_err(map_err)?;
        let rep = plan_link_repairs(&tree).map_err(map_err)?;
        if json_mode {
            let _ = writeln!(
                stdout,
                "{}",
                serde_json::to_string_pretty(&json!({
                    "dry_run": true,
                    "frontmatter_fixed": updates.len(),
                    "index_updates": idx.updates.len(),
                    "link_repairs": rep.updates.len(),
                }))
                .unwrap()
            );
        } else {
            let _ = writeln!(
                stdout,
                "dry-run: {} index update(s), {} link repair(s), {} frontmatter change(s)",
                idx.updates.len(),
                rep.updates.len(),
                updates.len()
            );
        }
        return Ok(0);
    }

    let mut fm_fixed = 0usize;
    if !updates.is_empty() {
        let mut ledger = ReviewLedger::load(&state).map_err(map_err)?;
        let receipts = apply_updates_with_options(
            &repo,
            &updates,
            &WriteOptions::from_io_config(&config.io),
            Some(&state),
        )
        .map_err(map_err)?;
        fm_fixed = receipts.len();
        ledger.record(
            "sync: normalize frontmatter",
            &updates,
            &receipts,
            config.review.undo_depth,
        );
        ledger.save(&state).map_err(map_err)?;
    }
    drop(_lock);
    let report = reconcile_once(&repo, &config, &ignore, &state).map_err(map_err)?;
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
                "diagnostics": report.diagnostics,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(
            stdout,
            "synced: {} index(es) updated, {} link(s) repaired, {} frontmatter fixed, {} doc(s) reindexed",
            report.indexes_updated, report.links_repaired, fm_fixed, report.search_reindexed
        );
    }
    Ok(0)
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

fn cmd_get(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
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
    if json_mode {
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&slice).unwrap());
    } else {
        for (offset, line) in slice.lines.iter().enumerate() {
            let _ = writeln!(stdout, "{}: {line}", slice.from_line + offset);
        }
    }
    Ok(0)
}

fn cmd_codemap(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err((
            ExitClass::UsageError,
            "codemap requires a subcommand: verify | recommend | reverse-index".into(),
        ));
    };
    let tail = &args[1..];
    match sub {
        "verify" => {
            let (repo, arcana_snap, json_mode) = parse_common_flags(tail)?;
            let Some(snap) = arcana_snap else {
                return Err((
                    ExitClass::UsageError,
                    "codemap verify requires --arcana <dir>".into(),
                ));
            };
            let (config, _) = Config::load(&repo).map_err(map_err)?;
            let ignore =
                IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
            let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
            let mut entries = Vec::new();
            for folder in tree.folders.values() {
                for path in &folder.direct_files {
                    let rel = path.strip_prefix(&repo).unwrap_or(path);
                    if let Ok(text) = fs::read_to_string(path) {
                        entries.extend(extract_codemap_entries(rel, &text, &config.codemap));
                    }
                }
            }
            let diags = verify_against_arcana(&snap, &entries).map_err(map_err)?;
            let has_errors = diags.iter().any(|d| d.severity == Severity::Error);
            if json_mode {
                let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&diags).unwrap());
            } else if diags.is_empty() {
                let _ = writeln!(stdout, "codemap verify: ok ({} target(s))", entries.len());
            } else {
                for d in &diags {
                    let _ = writeln!(stdout, "{d}");
                }
            }
            Ok(if has_errors { 1 } else { 0 })
        }
        "recommend" => {
            let mut repo =
                std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?;
            let mut arcana_snap = None;
            let mut json_mode = false;
            let mut doc_rel = None;
            let mut i = 0;
            while i < tail.len() {
                match tail[i].as_str() {
                    "--repo" => {
                        i += 1;
                        repo = repo_path(
                            tail.get(i)
                                .ok_or((ExitClass::UsageError, "--repo requires a value".into()))?,
                        )?;
                    }
                    "--arcana" => {
                        i += 1;
                        arcana_snap =
                            Some(PathBuf::from(tail.get(i).ok_or((
                                ExitClass::UsageError,
                                "--arcana requires a value".into(),
                            ))?));
                    }
                    "--json" => json_mode = true,
                    other if other.starts_with('-') => {
                        return Err((ExitClass::UsageError, format!("unknown flag {other}")));
                    }
                    other => doc_rel = Some(other.to_owned()),
                }
                i += 1;
            }
            let Some(snap) = arcana_snap else {
                return Err((
                    ExitClass::UsageError,
                    "codemap recommend requires --arcana <dir>".into(),
                ));
            };
            let Some(doc_rel) = doc_rel else {
                return Err((
                    ExitClass::UsageError,
                    "codemap recommend requires <doc-path>".into(),
                ));
            };
            let target =
                verify_no_symlink_components(&repo, Path::new(&doc_rel)).map_err(io_err)?;
            let text =
                fs::read_to_string(target).map_err(|e| (ExitClass::IoError, e.to_string()))?;
            let recs = recommend_codemap_targets(&snap, &text, 10).map_err(map_err)?;
            if json_mode {
                let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&recs).unwrap());
            } else {
                for rec in &recs {
                    let _ = writeln!(
                        stdout,
                        "- `{}` (score {:.1})",
                        rec.target.display_token(),
                        rec.score
                    );
                }
            }
            Ok(0)
        }
        "reverse-index" => {
            let (repo, _, json_mode) = parse_common_flags(tail)?;
            let (config, _) = Config::load(&repo).map_err(map_err)?;
            let ignore =
                IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
            let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
            let mut entries = Vec::new();
            for folder in tree.folders.values() {
                for path in &folder.direct_files {
                    let rel = path.strip_prefix(&repo).unwrap_or(path);
                    if let Ok(text) = fs::read_to_string(path) {
                        entries.extend(extract_codemap_entries(rel, &text, &config.codemap));
                    }
                }
            }
            let rev = ReverseIndex::build(&entries);
            if json_mode {
                let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&rev).unwrap());
            } else {
                let _ = writeln!(stdout, "{}", rev.render_markdown("Reverse Code Index"));
            }
            Ok(0)
        }
        other => Err((
            ExitClass::UsageError,
            format!("unknown codemap subcommand {other:?}"),
        )),
    }
}

fn cmd_review(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err((
            ExitClass::UsageError,
            "review requires a subcommand: list | clear".into(),
        ));
    };
    let (repo, _, json_mode) = parse_common_flags(&args[1..])?;
    let state = state_root(&repo);
    match sub {
        "list" => {
            let queue = ReviewQueue::load(&state).map_err(map_err)?;
            if json_mode {
                let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&queue).unwrap());
            } else if queue.items.is_empty() {
                let _ = writeln!(stdout, "review queue: empty");
            } else {
                for item in &queue.items {
                    let _ = writeln!(
                        stdout,
                        "{}: {}:{} broken '{}' ({} candidate(s))",
                        item.id,
                        item.source_file.display(),
                        item.line,
                        item.broken_target,
                        item.candidates.len()
                    );
                }
            }
            Ok(0)
        }
        "clear" => {
            let _lock = StateLock::acquire(&state).map_err(io_err)?;
            ReviewQueue::default().save(&state).map_err(map_err)?;
            if json_mode {
                let _ = writeln!(stdout, "{{\"cleared\":true}}");
            } else {
                let _ = writeln!(stdout, "review queue cleared");
            }
            Ok(0)
        }
        other => Err((
            ExitClass::UsageError,
            format!("unknown review subcommand {other:?}"),
        )),
    }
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

fn cmd_watch(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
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

    let opts = WatchOptions {
        poll_interval: Duration::from_millis(poll_ms),
        max_cycles: once.then_some(1),
    };
    watch_loop(&repo, &config, &ignore, &state, &opts, stop, |report| {
        let _ = writeln!(
            stdout,
            "watch cycle: {} index(es), {} repair(s), {} reindexed, {} diagnostic(s)",
            report.indexes_updated,
            report.links_repaired,
            report.search_reindexed,
            report.diagnostics.len()
        );
    })
    .map_err(map_err)?;
    Ok(0)
}

fn cmd_status(args: &[String], stdout: &mut dyn Write) -> Result<i32, (ExitClass, String)> {
    let (repo, _, json_mode) = parse_common_flags(args)?;
    let (config, cfg_path) = Config::load(&repo).map_err(map_err)?;
    let ignore = IgnoreMatcher::load(&repo, &config.files.exclude_patterns).map_err(map_err)?;
    let tree = scan_docs_tree(&repo, &config, &ignore).map_err(map_err)?;
    let state = state_root(&repo);
    let index = SearchIndex::load(&state);
    let ledger = ReviewLedger::load(&state).map_err(map_err)?;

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

fn json_diagnostics_enabled(arguments: &[String]) -> bool {
    std::env::var("WARLOCK_DIAGNOSTIC_FORMAT")
        .map(|v| v.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
        || arguments
            .iter()
            .any(|a| a == "--json" || a == "--format=json")
}

fn emit_error(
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
        "Usage: scribe <check|sync|mv|search|get|codemap|review|demon|undo|watch|status|version|help> [options]\n       scribe check [--repo <path>] [--arcana <snapshot>] [--json] [--no-write-cache]"
    );
}
