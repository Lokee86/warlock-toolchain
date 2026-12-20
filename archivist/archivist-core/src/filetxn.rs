use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use atomicwrites::{AllowOverwrite, AtomicFile, DisallowOverwrite};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::IoConfig;
use crate::diagnostics::ArchivistError;
use crate::model::FileUpdate;
use crate::pathutil::{create_state_dir_all, reject_symlink_path, verify_no_symlink_components};

const PENDING_TXN_REL: &str = "txn/pending.json";
const RETRY_BACKOFF_MS: &[u64] = &[10, 25, 50, 100, 200, 400];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WriteMode {
    /// Windows: in-place truncate+write (single minifilter event, AV-friendly) guarded by
    /// single-file pre-image WAL. Unix: atomic temp-file + `rename(2)`.
    Auto,
    /// Always truncate and write in place (avoids temp-file + rename bursts).
    InPlace,
    /// Always write to a sibling temp file and rename over target.
    Atomic,
}

impl WriteMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "inplace" | "in-place" => Self::InPlace,
            "atomic" => Self::Atomic,
            _ => Self::Auto,
        }
    }

    pub const fn use_in_place(self) -> bool {
        match self {
            Self::InPlace => true,
            Self::Atomic => false,
            Self::Auto => cfg!(windows),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteOptions {
    pub mode: WriteMode,
    pub max_concurrent_writes: usize,
    pub retry_attempts: usize,
    pub batch_yield_ms: u64,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self::from_io_config(&IoConfig::default())
    }
}

impl WriteOptions {
    pub fn from_io_config(cfg: &IoConfig) -> Self {
        let default_concurrency = if cfg!(windows) {
            4
        } else {
            thread::available_parallelism()
                .map(|n| n.get().min(8))
                .unwrap_or(4)
        };
        let max_concurrent_writes = if cfg.max_concurrent_writes == 0 {
            default_concurrency
        } else {
            cfg.max_concurrent_writes.max(1)
        };
        Self {
            mode: WriteMode::parse(&cfg.write_mode),
            max_concurrent_writes,
            retry_attempts: cfg.retry_attempts,
            batch_yield_ms: cfg.batch_yield_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedReceipt {
    pub path: PathBuf,
    pub before_sha256: Option<String>,
    pub after_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingWalEntry {
    path: PathBuf,
    before_text: Option<String>,
    expected_after_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingWal {
    entries: Vec<PendingWalEntry>,
}

/// Serialize document edits and finish any interrupted rollback before planning changes.
pub fn lock_documents(
    repo: &Path,
    config: &crate::Config,
    state: &Path,
) -> Result<crate::StateLock, ArchivistError> {
    let docs = verify_no_symlink_components(repo, Path::new(&config.docs_root))?;
    let lock = crate::StateLock::acquire(state)?;
    crate::ensure_state_dir_ignored(repo, state)?;
    recover_pending_txn(&docs, state)?;
    Ok(lock)
}

/// Applies a batch of `FileUpdate`s under `trusted_root` using default OS-tuned
/// concurrency and AV-friendly write semantics.
pub fn apply_updates(
    trusted_root: &Path,
    updates: &[FileUpdate],
) -> Result<Vec<AppliedReceipt>, ArchivistError> {
    apply_updates_with_options(trusted_root, updates, &WriteOptions::default(), None)
}

/// Applies a batch of `FileUpdate`s under `trusted_root`:
/// 1. Drops no-op updates (`old_text == new_text`) and coalesces duplicate target paths.
/// 2. Validates paths (zero symlink traversal) and verifies pre-images in parallel.
/// 3. If `wal_state_root` is provided, atomically writes a single pre-image WAL before
///    modifying target files, enabling crash recovery via `recover_pending_txn`.
/// 4. Pre-creates unique parent directories once and commits via a bounded worker pool
///    with transient OS lock retry (`ERROR_SHARING_VIOLATION` / `PermissionDenied`).
/// 5. Removes the WAL on clean commit and returns receipts in deterministic order.
pub fn apply_updates_with_options(
    trusted_root: &Path,
    updates: &[FileUpdate],
    options: &WriteOptions,
    wal_state_root: Option<&Path>,
) -> Result<Vec<AppliedReceipt>, ArchivistError> {
    let coalesced = coalesce_and_filter_updates(updates)?;
    if coalesced.is_empty() {
        return Ok(Vec::new());
    }

    // Phase 1: parallel path validation + pre-image read/verify (read-only).
    let verified = verify_phase_parallel(trusted_root, &coalesced)?;
    crate::pathutil::check_destinations(verified.iter().map(|item| item.safe_path.as_path()))?;

    // Optional single-file pre-image WAL written once before any target doc is touched.
    let wal_path = if let Some(state_root) = wal_state_root {
        let wal = PendingWal {
            entries: verified
                .iter()
                .map(|v| PendingWalEntry {
                    path: v.safe_path.clone(),
                    before_text: v.old_text.clone(),
                    expected_after_sha256: v.after_sha256.clone(),
                })
                .collect(),
        };
        Some(write_pending_wal(state_root, &wal)?)
    } else {
        None
    };

    // Pre-create unique parent directories once before concurrent writes start.
    let mut parents: BTreeSet<&Path> = BTreeSet::new();
    for item in &verified {
        if let Some(parent) = item.safe_path.parent() {
            parents.insert(parent);
        }
    }
    for parent in parents {
        fs::create_dir_all(parent)?;
    }

    // Phase 2: bounded parallel commit with transient-lock retries.
    let mut effective = options.clone();
    if wal_path.is_none() {
        effective.mode = WriteMode::Atomic;
    }
    commit_phase_bounded(&verified, &effective)?;
    if let Some(path) = wal_path {
        fs::remove_file(path)?;
    }

    Ok(verified
        .into_iter()
        .map(|v| AppliedReceipt {
            path: v.safe_path,
            before_sha256: v.before_sha256,
            after_sha256: v.after_sha256,
        })
        .collect())
}

/// Rolls back an interrupted transaction recorded in `<state_root>/txn/pending.json`.
/// Returns the number of files restored/removed (`0` if no pending WAL exists).
pub fn recover_pending_txn(
    trusted_root: &Path,
    state_root: &Path,
) -> Result<usize, ArchivistError> {
    let wal_path = verify_no_symlink_components(state_root, Path::new(PENDING_TXN_REL))?;
    let Some(wal): Option<PendingWal> = crate::state::load_json(state_root, PENDING_TXN_REL)?
    else {
        return Ok(0);
    };
    // Check the whole batch before rollback. Leave unrelated edits and the log intact.
    let mut targets = Vec::new();
    for entry in &wal.entries {
        let path = verify_no_symlink_components(trusted_root, &entry.path)?;
        if path == wal_path {
            return Err(ArchivistError::UnsafePath(
                "transaction targets its own recovery log".into(),
            ));
        }
        let current = read_current(&path)?;
        let unchanged = current == entry.before_text;
        if !unchanged
            && current.as_deref().map(sha256_hex).as_ref() != Some(&entry.expected_after_sha256)
        {
            return Err(ArchivistError::Conflict(format!(
                "cannot recover {}: unexpected contents, check {}",
                path.display(),
                wal_path.display()
            )));
        }
        targets.push((path, entry, unchanged));
    }
    crate::pathutil::check_destinations(targets.iter().map(|(p, _, _)| p.as_path()))?;
    let mut restored = 0;
    for (path, entry, unchanged) in targets {
        if unchanged {
            continue;
        }
        reject_symlink_path(&path)?;
        if sha256_hex(&fs::read_to_string(&path)?) != entry.expected_after_sha256 {
            return Err(ArchivistError::Conflict(format!(
                "file changed during recovery: {}",
                path.display()
            )));
        }
        match &entry.before_text {
            Some(before) => write_file_atomic(&path, before.as_bytes(), true)?,
            None => fs::remove_file(&path)?,
        }
        restored += 1;
    }
    fs::remove_file(wal_path)?;
    Ok(restored)
}

fn read_current(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

struct VerifiedUpdate {
    safe_path: PathBuf,
    old_text: Option<String>,
    new_text: String,
    before_sha256: Option<String>,
    after_sha256: String,
}

fn coalesce_and_filter_updates(updates: &[FileUpdate]) -> Result<Vec<FileUpdate>, ArchivistError> {
    // Preserve first-seen order while coalescing duplicate target paths.
    let mut order: Vec<PathBuf> = Vec::with_capacity(updates.len());
    let mut by_path: BTreeMap<PathBuf, FileUpdate> = BTreeMap::new();
    for u in updates {
        if let Some(existing) = by_path.get_mut(&u.path) {
            if u.old_text.as_ref() != Some(&existing.new_text) {
                return Err(ArchivistError::Conflict(format!(
                    "conflicting writes to {}",
                    u.path.display()
                )));
            }
            existing.new_text = u.new_text.clone();
        } else {
            order.push(u.path.clone());
            by_path.insert(u.path.clone(), u.clone());
        }
    }
    let mut out = Vec::with_capacity(order.len());
    for path in order {
        if let Some(u) = by_path.remove(&path)
            && u.old_text.as_deref() != Some(u.new_text.as_str())
        {
            out.push(u);
        }
    }
    Ok(out)
}

fn verify_phase_parallel(
    trusted_root: &Path,
    updates: &[FileUpdate],
) -> Result<Vec<VerifiedUpdate>, ArchivistError> {
    let worker_count = thread::available_parallelism()
        .map(|n| n.get().min(8))
        .unwrap_or(4)
        .min(updates.len().max(1));

    if worker_count <= 1 || updates.len() < 4 {
        return updates
            .iter()
            .map(|u| verify_one(trusted_root, u))
            .collect();
    }

    let next_idx = AtomicUsize::new(0);
    let mut slots: Vec<Option<Result<VerifiedUpdate, ArchivistError>>> =
        (0..updates.len()).map(|_| None).collect();

    let chunk_results: Vec<Vec<(usize, Result<VerifiedUpdate, ArchivistError>)>> =
        thread::scope(|s| {
            let mut handles = Vec::with_capacity(worker_count);
            for _ in 0..worker_count {
                let next_ref = &next_idx;
                handles.push(s.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let i = next_ref.fetch_add(1, Ordering::Relaxed);
                        if i >= updates.len() {
                            break;
                        }
                        local.push((i, verify_one(trusted_root, &updates[i])));
                    }
                    local
                }));
            }
            handles
                .into_iter()
                .map(|h| h.join().expect("verify worker panicked"))
                .collect()
        });

    for batch in chunk_results {
        for (i, res) in batch {
            slots[i] = Some(res);
        }
    }

    slots
        .into_iter()
        .map(|slot| slot.expect("missing verify slot"))
        .collect()
}

fn verify_one(trusted_root: &Path, update: &FileUpdate) -> Result<VerifiedUpdate, ArchivistError> {
    let safe_path = verify_no_symlink_components(trusted_root, &update.path)
        .map_err(|err| ArchivistError::UnsafePath(err.to_string()))?;
    let current = read_current(&safe_path)?;
    if current != update.old_text {
        return Err(ArchivistError::Conflict(format!(
            "file changed on disk before transaction commit: {}",
            safe_path.display()
        )));
    }
    let before_sha256 = current.as_deref().map(sha256_hex);
    let after_sha256 = sha256_hex(&update.new_text);
    Ok(VerifiedUpdate {
        safe_path,
        old_text: current,
        new_text: update.new_text.clone(),
        before_sha256,
        after_sha256,
    })
}

fn commit_phase_bounded(
    verified: &[VerifiedUpdate],
    options: &WriteOptions,
) -> Result<(), ArchivistError> {
    let workers = options
        .max_concurrent_writes
        .clamp(1, 32)
        .min(verified.len().max(1));
    if workers <= 1 || verified.len() < 2 {
        for item in verified {
            write_with_retry(item, options)?;
            if options.batch_yield_ms > 0 {
                thread::sleep(Duration::from_millis(options.batch_yield_ms.min(60_000)));
            }
        }
        return Ok(());
    }

    let next_idx = AtomicUsize::new(0);
    let first_err: std::sync::Mutex<Option<ArchivistError>> = std::sync::Mutex::new(None);

    thread::scope(|s| {
        for _ in 0..workers {
            let next_ref = &next_idx;
            let err_ref = &first_err;
            s.spawn(move || {
                loop {
                    if err_ref.lock().unwrap().is_some() {
                        break;
                    }
                    let i = next_ref.fetch_add(1, Ordering::Relaxed);
                    if i >= verified.len() {
                        break;
                    }
                    let item = &verified[i];
                    if let Err(err) = write_with_retry(item, options) {
                        let mut guard = err_ref.lock().unwrap();
                        if guard.is_none() {
                            *guard = Some(err);
                        }
                        break;
                    }
                    if options.batch_yield_ms > 0 {
                        thread::sleep(Duration::from_millis(options.batch_yield_ms.min(60_000)));
                    }
                }
            });
        }
    });

    if let Some(err) = first_err.into_inner().unwrap() {
        return Err(err);
    }
    Ok(())
}

fn write_with_retry(item: &VerifiedUpdate, options: &WriteOptions) -> Result<(), ArchivistError> {
    let path = &item.safe_path;
    let bytes = item.new_text.as_bytes();
    let attempts = options.retry_attempts.min(32) + 1;
    for attempt in 0..attempts {
        let result = (|| -> io::Result<()> {
            reject_symlink_path(path)?;
            if read_current(path)? != item.old_text {
                return Err(io::Error::other(format!(
                    "file changed before write: {}",
                    path.display()
                )));
            }
            if options.mode.use_in_place() && item.old_text.is_some() {
                return write_file_in_place(path, bytes);
            }
            write_file_atomic(path, bytes, item.old_text.is_some())
        })();
        match result {
            Ok(()) => return Ok(()),
            Err(err) if is_transient_lock_error(&err) && attempt + 1 < attempts => {
                thread::sleep(Duration::from_millis(
                    *RETRY_BACKOFF_MS.get(attempt).unwrap_or(&400),
                ));
            }
            Err(err) => return Err(err.into()),
        }
    }
    unreachable!("at least one write attempt")
}

fn write_file_in_place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).open(path)?;
    #[cfg(windows)]
    let links = winapi_util::file::information(&file)?.number_of_links();
    #[cfg(unix)]
    let links = {
        use std::os::unix::fs::MetadataExt;
        file.metadata()?.nlink()
    };
    #[cfg(not(any(windows, unix)))]
    let links = 0;
    if links != 1 {
        drop(file);
        return write_file_atomic(path, bytes, true);
    }
    file.set_len(0)?;
    file.write_all(bytes)?;
    file.sync_data()
}

fn write_file_atomic(path: &Path, bytes: &[u8], overwrite: bool) -> io::Result<()> {
    AtomicFile::new(
        path,
        if overwrite {
            AllowOverwrite
        } else {
            DisallowOverwrite
        },
    )
    .write(|file| {
        file.write_all(bytes)?;
        file.sync_all()
    })
    .map_err(|err| match err {
        atomicwrites::Error::Internal(io_err) | atomicwrites::Error::User(io_err) => io_err,
    })
}

fn is_transient_lock_error(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::PermissionDenied {
        return true;
    }
    // Windows: ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
    matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

fn write_pending_wal(state_root: &Path, wal: &PendingWal) -> Result<PathBuf, ArchivistError> {
    let wal_path = verify_no_symlink_components(state_root, Path::new(PENDING_TXN_REL))?;
    if let Some(parent) = wal_path.parent() {
        create_state_dir_all(parent)?;
    }
    reject_symlink_path(&wal_path)?;
    let encoded = serde_json::to_vec(wal)
        .map_err(|e| ArchivistError::InvalidConfig(format!("encode pending WAL: {e}")))?;
    write_file_atomic(&wal_path, &encoded, false)?;
    Ok(wal_path)
}

pub fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    format!("sha256:{digest:x}")
}
