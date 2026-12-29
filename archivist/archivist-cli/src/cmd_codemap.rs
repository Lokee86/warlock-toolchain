//! `scribe codemap` subcommands: authored code-map extraction, Arcana
//! verification, candidate recommendation, reverse index rendering, and
//! managed-block fixing (`inspect`, `check`, `fix`, `verify`, `recommend`,
//! `reverse-index`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use archivist_codemap::{
    CodemapEntry, ReverseIndex, extract_codemap_entries, recommend_codemap_targets,
    rewrite_codemap_block, verify_against_arcana, verify_codemap_paths_on_disk,
};
use archivist_core::{
    Config, DocsTree, FileUpdate, IgnoreMatcher, Severity, WriteOptions,
    apply_updates_with_options, scan_docs_tree, state_root, verify_no_symlink_components,
};
use archivist_links::ReviewLedger;
use serde_json::json;

use crate::{ExitClass, io_err, map_err, parse_common_flags, repo_path};
use warlock_cli_support::Output;

type CmdResult = Result<i32, (ExitClass, String)>;

/// Extracts authored codemap entries across the docs tree. Shared by every
/// `codemap` subcommand and `scribe check`.
pub fn collect_entries(repo: &Path, config: &Config, tree: &DocsTree) -> Vec<CodemapEntry> {
    let mut entries = Vec::new();
    for folder in tree.folders.values() {
        for path in &folder.direct_files {
            let rel = path.strip_prefix(repo).unwrap_or(path);
            if let Ok(text) = fs::read_to_string(path) {
                entries.extend(extract_codemap_entries(rel, &text, &config.codemap));
            }
        }
    }
    entries
}

fn load_tree(repo: &Path, config: &Config) -> Result<DocsTree, (ExitClass, String)> {
    let ignore = IgnoreMatcher::load(repo, &config.files.exclude_patterns).map_err(map_err)?;
    scan_docs_tree(repo, config, &ignore).map_err(map_err)
}

pub fn cmd_codemap(args: &[String], stdout: &mut dyn Write, output: &Output) -> CmdResult {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err((
            ExitClass::UsageError,
            "codemap requires a subcommand: inspect | check | fix | verify | recommend | reverse-index".into(),
        ));
    };
    let tail = &args[1..];
    match sub {
        "verify" => cmd_verify(tail, stdout, output),
        "recommend" => cmd_recommend(tail, stdout),
        "reverse-index" | "reverse" => cmd_reverse_index(tail, stdout),
        "inspect" => cmd_inspect(tail, stdout),
        "check" => cmd_check(tail, stdout, output),
        "fix" => cmd_fix(tail, stdout),
        other => Err((
            ExitClass::UsageError,
            format!("unknown codemap subcommand {other:?}"),
        )),
    }
}

fn cmd_verify(tail: &[String], stdout: &mut dyn Write, output: &Output) -> CmdResult {
    let (repo, arcana_snap, json_mode) = parse_common_flags(tail)?;
    let Some(snap) = arcana_snap else {
        return Err((
            ExitClass::UsageError,
            "codemap verify requires --arcana <dir>".into(),
        ));
    };
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let tree = load_tree(&repo, &config)?;
    let entries = collect_entries(&repo, &config, &tree);
    let diags = verify_against_arcana(&snap, &entries).map_err(map_err)?;
    let has_errors = diags.iter().any(|d| d.severity == Severity::Error);
    if json_mode {
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&diags).unwrap());
    } else if diags.is_empty() {
        if !output.is_quiet() {
            let _ = writeln!(stdout, "codemap verify: ok ({} target(s))", entries.len());
        }
    } else {
        for d in &diags {
            let _ = writeln!(stdout, "{d}");
        }
    }
    Ok(if has_errors { 1 } else { 0 })
}

struct RecommendFlags {
    repo: PathBuf,
    arcana_snap: Option<PathBuf>,
    json_mode: bool,
    doc_rel: Option<String>,
}

fn parse_recommend_flags(tail: &[String]) -> Result<RecommendFlags, (ExitClass, String)> {
    let mut repo = std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?;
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
                arcana_snap = Some(PathBuf::from(
                    tail.get(i)
                        .ok_or((ExitClass::UsageError, "--arcana requires a value".into()))?,
                ));
            }
            "--json" => json_mode = true,
            other if other.starts_with('-') => {
                return Err((ExitClass::UsageError, format!("unknown flag {other}")));
            }
            other => doc_rel = Some(other.to_owned()),
        }
        i += 1;
    }
    Ok(RecommendFlags {
        repo,
        arcana_snap,
        json_mode,
        doc_rel,
    })
}

fn cmd_recommend(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let flags = parse_recommend_flags(tail)?;
    let (repo, json_mode) = (flags.repo, flags.json_mode);
    let Some(snap) = flags.arcana_snap else {
        return Err((
            ExitClass::UsageError,
            "codemap recommend requires --arcana <dir>".into(),
        ));
    };
    let Some(doc_rel) = flags.doc_rel else {
        return Err((
            ExitClass::UsageError,
            "codemap recommend requires <doc-path>".into(),
        ));
    };
    let target = verify_no_symlink_components(&repo, Path::new(&doc_rel)).map_err(io_err)?;
    let text = fs::read_to_string(target).map_err(|e| (ExitClass::IoError, e.to_string()))?;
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

fn cmd_reverse_index(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let (repo, _, json_mode) = parse_common_flags(tail)?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let tree = load_tree(&repo, &config)?;
    let entries = collect_entries(&repo, &config, &tree);
    let rev = ReverseIndex::build(&entries);
    if json_mode {
        let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&rev).unwrap());
    } else {
        let _ = writeln!(stdout, "{}", rev.render_markdown("Reverse Code Index"));
    }
    Ok(0)
}

fn cmd_inspect(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let (repo, arcana_snap, json_mode) = parse_common_flags(tail)?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let tree = load_tree(&repo, &config)?;
    let entries = collect_entries(&repo, &config, &tree);
    let arcana_diags = match &arcana_snap {
        Some(snap) => verify_against_arcana(snap, &entries).map_err(map_err)?,
        None => Vec::new(),
    };
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "count": entries.len(),
                "entries": entries,
                "arcana_diagnostics": arcana_diags,
            }))
            .unwrap()
        );
    } else {
        for entry in &entries {
            let _ = writeln!(
                stdout,
                "{}:{} `{}`",
                entry.doc_path.display(),
                entry.line,
                entry.target.display_token()
            );
        }
        let _ = writeln!(stdout, "codemap inspect: {} entr(ies)", entries.len());
        for d in &arcana_diags {
            let _ = writeln!(stdout, "{d}");
        }
    }
    Ok(0)
}

/// `scribe codemap check`: verifies on-disk codemap paths (always) plus Arcana
/// targets (with `--arcana`). Exits 0 when clean, 1 on missing/stale targets.
fn cmd_check(tail: &[String], stdout: &mut dyn Write, output: &Output) -> CmdResult {
    let (repo, arcana_snap, json_mode) = parse_common_flags(tail)?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let tree = load_tree(&repo, &config)?;
    let entries = collect_entries(&repo, &config, &tree);
    let mut diags = verify_codemap_paths_on_disk(&repo, &entries);
    if let Some(snap) = arcana_snap {
        diags.extend(verify_against_arcana(&snap, &entries).map_err(map_err)?);
    }
    let has_errors = diags.iter().any(|d| d.severity == Severity::Error);
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": !has_errors,
                "entries": entries.len(),
                "diagnostics": diags,
            }))
            .unwrap()
        );
    } else if diags.is_empty() {
        if !output.is_quiet() {
            let _ = writeln!(stdout, "codemap check: ok ({} entr(ies))", entries.len());
        }
    } else {
        for d in &diags {
            let _ = writeln!(stdout, "{d}");
        }
    }
    Ok(if has_errors { 1 } else { 0 })
}

/// `scribe codemap fix [--dry-run]`: rewrites the managed codemap block of
/// every doc containing authored entries or a managed block, dropping stale
/// targets. Honours `--dry-run` with zero writes.
fn cmd_fix(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let dry_run = tail.iter().any(|a| a == "--dry-run");
    let filtered: Vec<String> = tail.iter().filter(|a| *a != "--dry-run").cloned().collect();
    let (repo, arcana_snap, json_mode) = parse_common_flags(&filtered)?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let tree = load_tree(&repo, &config)?;
    let entries = collect_entries(&repo, &config, &tree);
    let stale = stale_targets(&repo, &entries, arcana_snap.as_deref())?;
    let updates = plan_fix_updates(&repo, &config, &entries, &stale)?;

    if dry_run {
        if json_mode {
            let _ = writeln!(
                stdout,
                "{}",
                serde_json::to_string_pretty(&json!({
                    "dry_run": true,
                    "stale_targets": stale.len(),
                    "updates": updates.len(),
                }))
                .unwrap()
            );
        } else {
            let _ = writeln!(
                stdout,
                "dry-run: {} doc(s) would be rewritten, {} stale target(s)",
                updates.len(),
                stale.len()
            );
        }
        return Ok(0);
    }

    let state = state_root(&repo);
    let _lock = archivist_core::filetxn::lock_documents(&repo, &config, &state).map_err(map_err)?;
    let mut ledger = ReviewLedger::load(&state).map_err(map_err)?;
    let receipts = apply_updates_with_options(
        &repo,
        &updates,
        &WriteOptions::from_io_config(&config.io),
        Some(&state),
    )
    .map_err(map_err)?;
    ledger.record(
        "codemap: fix stale targets",
        &updates,
        &receipts,
        config.review.undo_depth,
    );
    ledger.save(&state).map_err(map_err)?;
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "updated": receipts.len(),
                "stale_targets": stale.len(),
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(
            stdout,
            "codemap fix: {} doc(s) rewritten, {} stale target(s) dropped",
            receipts.len(),
            stale.len()
        );
    }
    Ok(0)
}

/// Computes the set of authored codemap targets that no longer resolve: paths
/// missing on disk plus (with `--arcana`) targets the snapshot rejects.
fn stale_targets(
    repo: &Path,
    entries: &[CodemapEntry],
    arcana_snap: Option<&Path>,
) -> Result<Vec<archivist_codemap::CodeTarget>, (ExitClass, String)> {
    let mut stale = std::collections::BTreeSet::new();
    let path_diags = verify_codemap_paths_on_disk(repo, entries);
    for entry in entries {
        let missing = path_diags.iter().any(|d| {
            d.path.as_deref() == Some(entry.doc_path.as_path()) && d.line == Some(entry.line)
        });
        if missing {
            stale.insert(entry.target.clone());
        }
    }
    if let Some(snap) = arcana_snap {
        let arcana_diags = verify_against_arcana(snap, entries).map_err(map_err)?;
        let stale_lines: std::collections::BTreeSet<(PathBuf, usize)> = arcana_diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .filter_map(|d| Some((d.path.clone()?, d.line?)))
            .collect();
        for entry in entries {
            if stale_lines.contains(&(entry.doc_path.clone(), entry.line)) {
                stale.insert(entry.target.clone());
            }
        }
    }
    Ok(stale.into_iter().collect())
}

fn plan_fix_updates(
    repo: &Path,
    config: &Config,
    entries: &[CodemapEntry],
    stale: &[archivist_codemap::CodeTarget],
) -> Result<Vec<FileUpdate>, (ExitClass, String)> {
    let mut docs: std::collections::BTreeMap<PathBuf, Vec<archivist_codemap::CodeTarget>> =
        std::collections::BTreeMap::new();
    for entry in entries {
        docs.entry(entry.doc_path.clone())
            .or_default()
            .push(entry.target.clone());
    }
    let mut updates = Vec::new();
    for (doc_rel, mut targets) in docs {
        targets.sort();
        targets.dedup();
        let doc_abs = verify_no_symlink_components(repo, &doc_rel).map_err(io_err)?;
        let Ok(text) = fs::read_to_string(&doc_abs) else {
            continue;
        };
        if let Some(new_text) =
            rewrite_codemap_block(&text, &config.markers.prefix, &targets, stale)
        {
            updates.push(FileUpdate {
                path: doc_abs,
                old_text: Some(text),
                new_text,
            });
        }
    }
    Ok(updates)
}

/// Builds the `FileUpdate`s that render the reverse index into every
/// configured `[reverse_index].roots` directory as `<root>/reverse-index.md`.
/// `scribe sync --reverse` applies these; `scribe check --reverse` reports
/// them as `REVERSE_INDEX_STALE` warnings without writing.
pub fn plan_reverse_index_updates(
    repo: &Path,
    config: &Config,
    entries: &[CodemapEntry],
) -> Vec<FileUpdate> {
    let mut updates = Vec::new();
    if config.reverse_index.roots.is_empty() {
        return updates;
    }
    let rev = ReverseIndex::build(entries);
    let text = rev.render_markdown("Reverse Code Index");
    for root in &config.reverse_index.roots {
        let rel = Path::new(root).join("reverse-index.md");
        let Ok(abs) = verify_no_symlink_components(repo, &rel) else {
            continue;
        };
        let old_text = fs::read_to_string(&abs).ok();
        if old_text.as_deref() == Some(text.as_str()) {
            continue;
        }
        updates.push(FileUpdate {
            path: abs,
            old_text,
            new_text: text.clone(),
        });
    }
    updates
}
