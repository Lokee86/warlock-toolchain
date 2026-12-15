//! Debounced documentation watcher and fail-closed reconciliation runner for Archivist.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use archivist_core::config::Config;
use archivist_core::diagnostics::{ArchivistError, Diagnostic};
use archivist_core::filetxn::{WriteOptions, apply_updates_with_options, lock_documents};
use archivist_core::ignore::IgnoreMatcher;
use archivist_core::pathutil::StateLock;
use archivist_core::scan::scan_docs_tree;
use archivist_links::{ReviewLedger, ReviewQueue, plan_indexes, plan_link_repairs, validate_links};
use archivist_search::SearchIndex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct WatchOptions {
    pub poll_interval: Duration,
    pub max_cycles: Option<usize>,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(500),
            max_cycles: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WatchCycleReport {
    pub indexes_updated: usize,
    pub links_repaired: usize,
    pub search_reindexed: usize,
    pub review_queued: usize,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub pid: u32,
    pub running: bool,
    pub started_at: u64,
    pub last_cycle_at: u64,
    pub cycles: usize,
    pub repo_root: String,
}

impl DaemonStatus {
    pub fn load(state_root: &Path) -> Result<Option<Self>, ArchivistError> {
        archivist_core::state::load_json(state_root, "demon/status.json")
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        archivist_core::state::save_json(state_root, "demon/status.json", self)
    }
}

fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Runs one fail-closed reconciliation cycle: updates recursive `INDEX.md` files,
/// repairs uniquely relocated broken links, records undo receipts, refreshes the
/// BM25 search index, and validates remaining links.
pub fn reconcile_once(
    repo_root: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
    state_root: &Path,
) -> Result<WatchCycleReport, ArchivistError> {
    let _lock = lock_documents(repo_root, config, state_root)?;
    let options = WriteOptions::from_io_config(&config.io);
    let mut ledger = ReviewLedger::load(state_root)?;
    let mut report = WatchCycleReport::default();

    let tree = scan_docs_tree(repo_root, config, ignore)?;
    let idx_plan = plan_indexes(&tree, config)?;
    if !idx_plan.updates.is_empty() {
        let receipts =
            apply_updates_with_options(repo_root, &idx_plan.updates, &options, Some(state_root))?;
        report.indexes_updated = receipts.len();
        ledger.record(
            "watch: reconcile indexes",
            &idx_plan.updates,
            &receipts,
            config.review.undo_depth,
        );
        ledger.save(state_root)?;
    }

    let tree = scan_docs_tree(repo_root, config, ignore)?;
    let repair_plan = plan_link_repairs(&tree)?;
    if !repair_plan.updates.is_empty() {
        let receipts = apply_updates_with_options(
            repo_root,
            &repair_plan.updates,
            &options,
            Some(state_root),
        )?;
        report.links_repaired = receipts.len();
        ledger.record(
            "watch: repair links",
            &repair_plan.updates,
            &receipts,
            config.review.undo_depth,
        );
        ledger.save(state_root)?;
    }

    let mut search_index = SearchIndex::load(state_root);
    let stats = search_index.refresh(repo_root, config, ignore)?;
    report.search_reindexed = stats.reindexed;
    if stats.reindexed > 0 || stats.removed > 0 {
        search_index.save(state_root)?;
    }

    let tree = scan_docs_tree(repo_root, config, ignore)?;
    let queue = ReviewQueue::collect_ambiguous_links(&tree)?;
    report.review_queued = queue.items.len();
    queue.save(state_root)?;
    report.diagnostics = validate_links(&tree)?;
    Ok(report)
}

/// Runs a host-cancellable debounced watch loop over `config.docs_root`.
pub fn watch_loop(
    repo_root: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
    state_root: &Path,
    options: &WatchOptions,
    stop: Arc<AtomicBool>,
    mut on_cycle: impl FnMut(&WatchCycleReport),
) -> Result<usize, ArchivistError> {
    let _watch_lock = StateLock::acquire(&state_root.join("demon"))?;
    let mut cycles = 0usize;
    let mut status = DaemonStatus {
        pid: std::process::id(),
        running: true,
        started_at: unix_now_secs(),
        last_cycle_at: 0,
        cycles: 0,
        repo_root: repo_root.to_string_lossy().into_owned(),
    };
    status.save(state_root)?;
    let result = (|| -> Result<usize, ArchivistError> {
        loop {
            let report = reconcile_once(repo_root, config, ignore, state_root)?;
            let prev_state = snapshot_mtimes(repo_root, config, ignore)?;
            on_cycle(&report);
            cycles += 1;
            status.cycles = cycles;
            status.last_cycle_at = unix_now_secs();
            if options.max_cycles.is_some_and(|max| cycles >= max)
                || !DaemonStatus::load(state_root)?.is_some_and(|s| s.running)
            {
                return Ok(cycles);
            }
            status.save(state_root)?;
            loop {
                if stop.load(Ordering::Relaxed) {
                    return Ok(cycles);
                }
                thread::sleep(options.poll_interval);
                if stop.load(Ordering::Relaxed)
                    || !DaemonStatus::load(state_root)?.is_some_and(|s| s.running)
                {
                    return Ok(cycles);
                }
                if snapshot_mtimes(repo_root, config, ignore)? != prev_state {
                    break;
                }
            }
        }
    })();
    status.running = false;
    status.save(state_root)?;
    result
}

fn snapshot_mtimes(
    repo_root: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
) -> Result<BTreeMap<String, (u64, u128)>, ArchivistError> {
    let tree = scan_docs_tree(repo_root, config, ignore)?;
    let mut state = BTreeMap::new();
    for folder in tree.folders.values() {
        for path in folder
            .direct_files
            .iter()
            .chain(folder.stub_files.iter())
            .chain(folder.index_path.is_file().then_some(&folder.index_path))
        {
            if let Ok(meta) = fs::metadata(path) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                state.insert(path.to_string_lossy().into_owned(), (meta.len(), mtime));
            }
        }
    }
    Ok(state)
}
