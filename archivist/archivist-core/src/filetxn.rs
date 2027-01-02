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

pub const REVIEW_LEDGER_REL: &str = "review/ledger.json";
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
    // Explicit null means a deletion. A missing key is a malformed journal.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    expected_after_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LedgerChange {
    before_sha256: Option<String>,
    after_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingWal {
    entries: Vec<PendingWalEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ledger: Option<LedgerChange>,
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
    recover_pending_with(state, |wal| {
        if wal.ledger.is_none() {
            return docs.as_path();
        }
        config.transaction_root(repo, &docs, wal.entries.iter().map(|e| e.path.as_path()))
    })?;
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

    let wal_path = wal_state_root
        .map(|root| write_pending_wal(root, &PendingWal::new(&verified)))
        .transpose()?;
    let mut effective = options.clone();
    if wal_path.is_none() {
        effective.mode = WriteMode::Atomic;
    }
    write_documents(&verified, &effective)?;
    if let Some(path) = wal_path {
        fs::remove_file(path)?;
    }
    Ok(receipts(&verified))
}

impl PendingWal {
    fn new(verified: &[VerifiedUpdate]) -> Self {
        Self {
            entries: verified
                .iter()
                .map(|v| PendingWalEntry {
                    path: v.safe_path.clone(),
                    before_text: v.old_text.clone(),
                    expected_after_sha256: Some(v.after_sha256.clone()),
                })
                .collect(),
            ledger: None,
        }
    }
    fn preflight_rollback(
        &mut self,
        trusted_root: &Path,
        wal_path: &Path,
        ledger: &Path,
    ) -> Result<(), ArchivistError> {
        // Preflight the whole batch before rollback, then recheck each file at the write.
        for entry in &mut self.entries {
            if entry.expected_after_sha256.is_none()
                && (self.ledger.is_none() || entry.before_text.is_none())
            {
                return Err(ArchivistError::InvalidConfig(
                    "incomplete deletion record".into(),
                ));
            }
            entry.path = verify_no_symlink_components(trusted_root, &entry.path)?;
            entry.needs_restore()?;
        }
        check_targets(&self.entries, wal_path, ledger)?;
        Ok(())
    }
}

fn write_documents(
    verified: &[VerifiedUpdate],
    options: &WriteOptions,
) -> Result<(), ArchivistError> {
    // Pre-create unique parent directories once before concurrent writes start.
    let mut parents: BTreeSet<&Path> = BTreeSet::new();
    for item in verified {
        if let Some(parent) = item.safe_path.parent() {
            parents.insert(parent);
        }
    }
    for parent in parents {
        fs::create_dir_all(parent)?;
    }

    commit_phase_bounded(verified, options)
}

fn receipts(verified: &[VerifiedUpdate]) -> Vec<AppliedReceipt> {
    verified
        .iter()
        .map(|v| AppliedReceipt {
            path: v.safe_path.clone(),
            before_sha256: v.before_sha256.clone(),
            after_sha256: v.after_sha256.clone(),
        })
        .collect()
}

/// Snapshot the exact ledger bytes under the document lock. The ledger is
/// replaced last, so its digest distinguishes a committed edit from a rollback.
pub struct LedgerFile<'a> {
    state: &'a Path,
    path: PathBuf,
    before: Option<String>,
}

impl<'a> LedgerFile<'a> {
    pub fn open<T: serde::de::DeserializeOwned + Default>(
        state: &'a Path,
    ) -> Result<(Self, T), ArchivistError> {
        let path = verify_no_symlink_components(state, Path::new(REVIEW_LEDGER_REL))?;
        let before = read_current(&path)?;
        let value = before
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| ArchivistError::InvalidConfig(format!("{}: {e}", path.display())))?
            .unwrap_or_default();
        Ok((
            Self {
                state,
                path,
                before,
            },
            value,
        ))
    }

    /// Journal every destination, link and removed file before the first write.
    pub fn commit<T: Serialize>(
        self,
        docs: &Path,
        updates: &[FileUpdate],
        removals: &[(PathBuf, String)],
        options: &WriteOptions,
        next_ledger: impl FnOnce(&[AppliedReceipt]) -> T,
    ) -> Result<Vec<AppliedReceipt>, ArchivistError> {
        let verified = verify_phase_parallel(docs, &coalesce_and_filter_updates(updates)?)?;
        let receipts = receipts(&verified);
        let next = serde_json::to_string_pretty(&next_ledger(&receipts))
            .map_err(|e| ArchivistError::InvalidConfig(e.to_string()))?;
        let wal = self.prepare(docs, &verified, removals, &next)?;
        let deletions = &wal.entries[verified.len()..];
        let log = write_pending_wal(self.state, &wal)?;
        // In-place writes can leave partial bytes indistinguishable from user edits.
        let atomic = WriteOptions {
            mode: WriteMode::Atomic,
            ..options.clone()
        };
        let commit = write_documents(&verified, &atomic)
            .and_then(|()| deletions.iter().try_for_each(PendingWalEntry::remove))
            .and_then(|()| self.publish(&next));
        if let Err(err) = commit {
            recover_pending_txn(docs, self.state)?;
            return Err(err);
        }
        fs::remove_file(&log).map_err(|err| {
            io::Error::other(format!(
                "edit committed, do not repeat it: could not clear {}: {err}",
                log.display()
            ))
        })?;
        Ok(receipts)
    }

    fn prepare(
        &self,
        docs: &Path,
        verified: &[VerifiedUpdate],
        removals: &[(PathBuf, String)],
        next: &str,
    ) -> Result<PendingWal, ArchivistError> {
        if self.before.as_deref() == Some(next) {
            return Err(ArchivistError::Conflict("unchanged review ledger".into()));
        }
        let mut wal = PendingWal::new(verified);
        for (path, text) in removals {
            wal.entries.push(PendingWalEntry {
                path: verify_no_symlink_components(docs, path)?,
                before_text: Some(text.clone()),
                expected_after_sha256: None,
            });
        }
        wal.ledger = Some(LedgerChange {
            before_sha256: self.before.as_deref().map(sha256_hex),
            after_sha256: sha256_hex(next),
        });
        let log = verify_no_symlink_components(self.state, Path::new(PENDING_TXN_REL))?;
        check_targets(&wal.entries, &log, &self.path)?;
        if let Some(parent) = self.path.parent() {
            create_state_dir_all(parent)?;
        }
        for entry in &wal.entries[verified.len()..] {
            entry.check_original()?;
        }
        Ok(wal)
    }

    fn publish(&self, next: &str) -> Result<(), ArchivistError> {
        reject_symlink_path(&self.path)?;
        if read_current(&self.path)? != self.before {
            return Err(ArchivistError::Conflict(
                "review ledger changed during edit".into(),
            ));
        }
        write_file_atomic(&self.path, next.as_bytes(), self.before.is_some())?;
        Ok(())
    }
}

fn check_targets(entries: &[PendingWalEntry], log: &Path, ledger: &Path) -> io::Result<()> {
    crate::pathutil::check_destinations(
        entries
            .iter()
            .map(|e| e.path.as_path())
            .chain([log, ledger]),
    )
}

impl PendingWalEntry {
    fn check_original(&self) -> Result<(), ArchivistError> {
        reject_symlink_path(&self.path)?;
        if read_current(&self.path)? != self.before_text {
            return Err(ArchivistError::Conflict(format!(
                "file changed before deletion: {}",
                self.path.display()
            )));
        }
        Ok(())
    }

    fn remove(&self) -> Result<(), ArchivistError> {
        self.check_original()?;
        fs::remove_file(&self.path)?;
        Ok(())
    }

    fn needs_restore(&self) -> Result<bool, ArchivistError> {
        reject_symlink_path(&self.path)?;
        let current = read_current(&self.path)?;
        if current == self.before_text {
            return Ok(false);
        }
        if current.as_deref().map(sha256_hex) != self.expected_after_sha256 {
            return Err(ArchivistError::Conflict(format!(
                "cannot recover {}: unexpected contents, check {PENDING_TXN_REL}",
                self.path.display()
            )));
        }
        Ok(true)
    }

    fn restore(&self) -> Result<usize, ArchivistError> {
        if !self.needs_restore()? {
            return Ok(0);
        }
        match &self.before_text {
            Some(before) => write_file_atomic(
                &self.path,
                before.as_bytes(),
                self.expected_after_sha256.is_some(),
            )?,
            None => fs::remove_file(&self.path)?,
        }
        Ok(1)
    }
}

impl LedgerChange {
    fn committed(&self, ledger: &Path) -> Result<bool, ArchivistError> {
        let current = read_current(ledger)?.as_deref().map(sha256_hex);
        if current.as_ref() == Some(&self.after_sha256) {
            return Ok(true);
        }
        if current != self.before_sha256 {
            return Err(ArchivistError::Conflict(format!(
                "cannot recover: unexpected review ledger contents at {}",
                ledger.display()
            )));
        }
        Ok(false)
    }
}

/// Roll back an interrupted transaction, or finish cleanup if its ledger was published.
/// Returns the number of files restored or removed.
pub fn recover_pending_txn(
    trusted_root: &Path,
    state_root: &Path,
) -> Result<usize, ArchivistError> {
    recover_pending_with(state_root, |_| trusted_root)
}

fn recover_pending_with<'a>(
    state_root: &Path,
    root_for: impl FnOnce(&PendingWal) -> &'a Path,
) -> Result<usize, ArchivistError> {
    let wal_path = verify_no_symlink_components(state_root, Path::new(PENDING_TXN_REL))?;
    let Some(mut wal): Option<PendingWal> = crate::state::load_json(state_root, PENDING_TXN_REL)?
    else {
        return Ok(0);
    };
    let ledger = verify_no_symlink_components(state_root, Path::new(REVIEW_LEDGER_REL))?;
    if let Some(change) = &wal.ledger
        && change.committed(&ledger)?
    {
        fs::remove_file(wal_path)?;
        return Ok(0);
    }
    let trusted_root = root_for(&wal);
    wal.preflight_rollback(trusted_root, &wal_path, &ledger)?;
    let mut restored = 0;
    // Restore deleted originals before removing any newly created copies.
    for entry in wal.entries.iter().rev() {
        restored += entry.restore()?;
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
