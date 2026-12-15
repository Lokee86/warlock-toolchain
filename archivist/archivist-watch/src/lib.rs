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
use archivist_core::filetxn::{WriteOptions, apply_updates_with_options, recover_pending_txn};
use archivist_core::ignore::IgnoreMatcher;
use archivist_core::pathutil::{StateLock, create_state_dir_all, reject_symlink_path};
use archivist_core::scan::scan_docs_tree;
use archivist_links::{
    ReviewLedger, ReviewQueue, plan_indexes, plan_link_repairs, validate_links,
};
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
    pub fn load(state_root: &Path) -> Option<Self> {
        let path = state_root.join("demon").join("status.json");
        let bytes = fs::read(path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        let dir = state_root.join("demon");
        create_state_dir_all(&dir)?;
        let path = dir.join("status.json");
        reject_symlink_path(&path)?;
        let encoded = serde_json::to_vec_pretty(self)
            .map_err(|e| ArchivistError::InvalidConfig(e.to_string()))?;
        fs::write(&path, encoded)?;
        Ok(())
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
    let _lock = StateLock::acquire(state_root)?;
    let _ = recover_pending_txn(repo_root, state_root)?;
    let write_opts = WriteOptions::from_io_config(&config.io);
    let mut report = WatchCycleReport::default();

    let tree = scan_docs_tree(repo_root, config, ignore)?;
    let idx_plan = plan_indexes(&tree, config)?;
    if !idx_plan.updates.is_empty() {
        let receipts =
            apply_updates_with_options(repo_root, &idx_plan.updates, &write_opts, Some(state_root))?;
        report.indexes_updated = receipts.len();
        let mut ledger = ReviewLedger::load(state_root);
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
            &write_opts,
            Some(state_root),
        )?;
        report.links_repaired = receipts.len();
        let mut ledger = ReviewLedger::load(state_root);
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
    let mut prev_state = snapshot_mtimes(repo_root, config, ignore)?;
    let mut cycles = 0usize;
    let mut status = DaemonStatus {
        pid: std::process::id(),
        running: true,
        started_at: unix_now_secs(),
        last_cycle_at: 0,
        cycles: 0,
        repo_root: repo_root.to_string_lossy().into_owned(),
    };
    let _ = status.save(state_root);

    let initial = reconcile_once(repo_root, config, ignore, state_root)?;
    on_cycle(&initial);
    cycles += 1;
    status.cycles = cycles;
    status.last_cycle_at = unix_now_secs();
    let _ = status.save(state_root);

    while !stop.load(Ordering::Relaxed) {
        if options.max_cycles.is_some_and(|max| cycles >= max) {
            break;
        }
        thread::sleep(options.poll_interval);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let current_state = snapshot_mtimes(repo_root, config, ignore)?;
        if current_state != prev_state {
            let report = reconcile_once(repo_root, config, ignore, state_root)?;
            on_cycle(&report);
            prev_state = snapshot_mtimes(repo_root, config, ignore)?;
            cycles += 1;
            status.cycles = cycles;
            status.last_cycle_at = unix_now_secs();
            let _ = status.save(state_root);
        }
    }
    status.running = false;
    let _ = status.save(state_root);
    Ok(cycles)
}

fn snapshot_mtimes(
    repo_root: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
) -> Result<BTreeMap<String, (u64, u64)>, ArchivistError> {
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
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                state.insert(path.to_string_lossy().into_owned(), (meta.len(), mtime));
            }
        }
    }
    Ok(state)
}
