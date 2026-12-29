use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::thread;

use atomicwrites::{AllowOverwrite, AtomicFile};
use sha2::{Digest, Sha256};

use crate::Change;
use crate::languages::for_path;
use crate::scan::python_config::project_analysis_config;

use super::stamp::{FileStamp, RACY_WINDOW_NS, file_stamp, now_ns};
use super::walk::relevant_files_with_stamps;
use super::{IgnorePolicy, RepositoryError};

pub const SOURCE_STATE_FILE: &str = "source-state-v1";
const MAGIC: &[u8; 8] = b"LEXSRC01";
const MAX_HASH_WORKERS: usize = 16;
const HASH_CHUNK_SIZE: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SourceStateEntry {
    pub(crate) stamp: FileStamp,
    pub(crate) content_id: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceState {
    pub(crate) recorded_at_ns: u128,
    pub(crate) state_digest: String,
    pub(crate) pyproject_config: String,
    pub(crate) entries: BTreeMap<String, SourceStateEntry>,
}

#[derive(Debug, Clone)]
pub(crate) struct SourceScan {
    ambiguous_manifest: Option<String>,
    pub(crate) state: SourceState,
    pub(crate) present_languages: Vec<String>,
    pub(crate) changes: Vec<Change>,
    pub(crate) clean_against_previous: bool,
    pub(crate) pyproject_config_unchanged: bool,
}

impl SourceScan {
    pub(crate) fn validate_manifests(&self, enabled: &[String]) -> Result<(), RepositoryError> {
        if let Some(key) = &self.ambiguous_manifest
            && crate::languages::language_enabled("rust", enabled)
        {
            return Err(RepositoryError::new(format!(
                "ambiguous Cargo manifest paths normalize to {key:?}"
            )));
        }
        Ok(())
    }
}

impl SourceState {
    pub(crate) fn load(path: &Path) -> Option<Self> {
        let data = fs::read(path).ok()?;
        decode(&data)
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), RepositoryError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let encoded = encode(self);
        AtomicFile::new(path, AllowOverwrite)
            .write(|file| file.write_all(&encoded))
            .map_err(|error| RepositoryError::new(format!("write source state: {error}")))?;
        Ok(())
    }

    pub(crate) fn scan(
        repository: &Path,
        previous: Option<&SourceState>,
    ) -> Result<SourceScan, RepositoryError> {
        Self::scan_internal(
            repository,
            previous,
            Some(&BTreeSet::new()),
            "scan.source_inventory",
        )
    }

    pub(crate) fn scan_rebuild(
        repository: &Path,
        previous: Option<&SourceState>,
    ) -> Result<SourceScan, RepositoryError> {
        Self::scan_internal(repository, previous, None, "scan.source_inventory")
    }

    pub(crate) fn confirm(
        repository: &Path,
        captured: &SourceState,
        rehash_all: bool,
    ) -> Result<SourceScan, RepositoryError> {
        let forced = BTreeSet::new();
        Self::scan_internal(
            repository,
            Some(captured),
            (!rehash_all).then_some(&forced),
            "scan.confirm_inventory",
        )
    }

    fn scan_internal(
        repository: &Path,
        previous: Option<&SourceState>,
        // None bypasses stamp reuse for every file.
        force_rehash: Option<&BTreeSet<String>>,
        stage: &str,
    ) -> Result<SourceScan, RepositoryError> {
        let total_started = crate::perf::start();
        let repository = absolute(repository)?;
        let canonical_root = fs::canonicalize(&repository).unwrap_or_else(|_| repository.clone());
        let policy = IgnorePolicy::load(&repository)?;
        let scan_started_ns = now_ns();

        let discovery_started = crate::perf::start();
        let discovered = relevant_files_with_stamps(&repository, &repository, &policy)?;
        if let Some(discovery_started) = discovery_started {
            crate::perf::emit(
                "scan.source_discovery",
                discovery_started.elapsed(),
                &[("discovered_files", discovered.len() as u64)],
            );
        }

        let mut present_languages = BTreeSet::new();
        let mut entries = BTreeMap::new();
        let mut to_hash: Vec<(String, PathBuf, Option<FileStamp>)> = Vec::new();
        let mut stat_skips = 0_u64;
        let clock_monotonic = previous.is_none_or(|prev| scan_started_ns >= prev.recorded_at_ns);
        let cached = previous.filter(|_| clock_monotonic);

        let mut manifests = BTreeSet::new();
        let mut ambiguous_manifest = None;
        for (relative, (full_path, stamp)) in discovered {
            let normalized = relative.to_string_lossy().replace('\\', "/");
            // A stale or repaired manifest must not disappear behind a
            // different file with the same slash-normalized inventory key.
            if normalized.rsplit('/').next() == Some("Cargo.toml")
                && !manifests.insert(normalized.clone())
            {
                ambiguous_manifest = Some(normalized.clone());
            }
            present_languages.extend(for_path(&normalized));
            if let Some(entry) = reusable_entry(cached, force_rehash, &normalized, stamp) {
                entries.insert(normalized, entry);
                stat_skips += 1;
                continue;
            }
            to_hash.push((normalized, full_path, stamp));
        }

        let hash_started = crate::perf::start();
        let hashed_count = to_hash.len() as u64;
        let hashed = hash_files_parallel(&canonical_root, &to_hash)?;
        let mut needs_state_save = !clock_monotonic;
        for (normalized, entry) in hashed {
            needs_state_save |= previous.is_some_and(|prev| {
                stamp_needs_save(prev, &normalized, entry.stamp, scan_started_ns)
            });
            entries.insert(normalized, entry);
        }
        if let Some(hash_started) = hash_started {
            crate::perf::emit(
                "scan.source_hash",
                hash_started.elapsed(),
                &[("hashed_files", hashed_count), ("stat_skips", stat_skips)],
            );
        }

        let pyproject_config = resolve_pyproject_config(&repository, &entries, previous);
        let state_digest = compute_state_digest(&entries);
        let state = SourceState {
            recorded_at_ns: scan_started_ns,
            state_digest,
            pyproject_config,
            entries,
        };

        let (changes, clean_against_previous, pyproject_config_unchanged) = previous
            .map(|prev| compare_inventory(prev, &state, needs_state_save))
            .unwrap_or_default();

        if let Some(total_started) = total_started {
            crate::perf::emit(
                stage,
                total_started.elapsed(),
                &[
                    ("discovered_files", state.entries.len() as u64),
                    ("stat_skips", stat_skips),
                    ("hashed_files", hashed_count),
                    ("changed_files", changes.len() as u64),
                ],
            );
        }

        Ok(SourceScan {
            state,
            ambiguous_manifest,
            present_languages: present_languages.into_iter().collect(),
            changes,
            clean_against_previous,
            pyproject_config_unchanged,
        })
    }

    pub(crate) fn defer_paths(&mut self, previous: &Self, paths: &[&str]) {
        for &path in paths {
            if let Some(mut entry) = previous.entries.get(path).copied() {
                // Never let the new scan timestamp certify a deferred, same-stamp edit.
                entry.stamp.mtime_ns = 0;
                self.entries.insert(path.to_owned(), entry);
            } else {
                self.entries.remove(path);
            }
            if path == "pyproject.toml" {
                self.pyproject_config.clone_from(&previous.pyproject_config);
            }
        }
        if !paths.is_empty() {
            self.state_digest = compute_state_digest(&self.entries);
        }
    }

    pub(crate) fn language_hashes(&self, language: &str) -> BTreeMap<String, (String, u64)> {
        let mut out = BTreeMap::new();
        for (path, entry) in &self.entries {
            if for_path(path).iter().any(|candidate| candidate == language) {
                let mut hex = String::with_capacity(7 + 64);
                hex.push_str("sha256:");
                for byte in entry.content_id {
                    use std::fmt::Write;
                    let _ = write!(&mut hex, "{byte:02x}");
                }
                out.insert(path.clone(), (hex, entry.stamp.size));
            }
        }
        out
    }

    pub(crate) fn scan_paths(
        repository: &Path,
        previous: Option<&SourceState>,
        paths: &[PathBuf],
    ) -> Result<SourceScan, RepositoryError> {
        let mut scan = TargetedScan::new(repository, previous)?;
        // An unverified baseline still requires validation of every supplied path.
        for raw in paths {
            scan.probe(raw)?;
        }
        scan.finish()
    }
}

struct TargetedScan<'a> {
    repository: PathBuf,
    canonical_root: PathBuf,
    policy: IgnorePolicy,
    previous: Option<&'a SourceState>,
    entries: BTreeMap<String, SourceStateEntry>,
    to_hash: Vec<(String, PathBuf, Option<FileStamp>)>,
    explicit_paths: BTreeSet<String>,
    force_full_scan: bool,
    #[cfg(windows)]
    folded: std::cell::OnceCell<HashMap<String, &'a str>>,
    #[cfg(not(windows))]
    checked_dirs: BTreeSet<PathBuf>,
}

impl<'a> TargetedScan<'a> {
    fn new(repository: &Path, previous: Option<&'a SourceState>) -> Result<Self, RepositoryError> {
        let repository = absolute(repository)?;
        let canonical_root = fs::canonicalize(&repository).unwrap_or_else(|_| repository.clone());
        let policy = IgnorePolicy::load(&repository)?;
        Ok(Self {
            repository,
            canonical_root,
            policy,
            previous,
            entries: previous
                .map(|state| state.entries.clone())
                .unwrap_or_default(),
            to_hash: Vec::new(),
            explicit_paths: BTreeSet::new(),
            force_full_scan: previous.is_none(),
            #[cfg(windows)]
            folded: std::cell::OnceCell::new(),
            #[cfg(not(windows))]
            checked_dirs: BTreeSet::new(),
        })
    }

    fn probe(&mut self, raw: &Path) -> Result<(), RepositoryError> {
        let relative = relative_path(&self.repository, raw)?;
        if relative.as_os_str().is_empty() {
            self.force_full_scan = true;
            return Ok(());
        }

        let native = relative.to_string_lossy();
        let normalized = native.replace('\\', "/");
        self.note_full_scan_conditions(&relative, &native, &normalized);
        if !self.probe_ancestors(&relative, raw)? {
            return Ok(());
        }

        let full = self.repository.join(&relative);
        self.probe_leaf(full, normalized, raw)
    }

    fn note_full_scan_conditions(&mut self, relative: &Path, native: &str, normalized: &str) {
        // A literal replacement character can alias invalid native bytes too.
        if native.contains(char::REPLACEMENT_CHARACTER)
            || (cfg!(not(windows)) && native.contains('\\'))
            || IgnorePolicy::is_ignore_file(relative)
        {
            self.force_full_scan = true;
        }
        if !self.force_full_scan
            && let Some(state) = self.previous
        {
            // A child event can be the only notice that a tracked file became a directory.
            self.force_full_scan = normalized
                .match_indices('/')
                .any(|(i, _)| state.entries.contains_key(&normalized[..i]));
            #[cfg(windows)]
            if !state.entries.contains_key(normalized) {
                let paths = self.folded.get_or_init(|| folded_paths(&state.entries));
                self.force_full_scan |= path_prefixes(normalized).any(|path| {
                    paths
                        .get(&path.to_lowercase())
                        .is_some_and(|old| *old != path)
                });
            }
        }
    }

    fn probe_ancestors(&mut self, relative: &Path, raw: &Path) -> Result<bool, RepositoryError> {
        match check_ancestors(&self.repository, &self.canonical_root, relative, raw)? {
            AncestorState::Directory => {
                #[cfg(not(windows))]
                if self.ancestor_alias_requires_full(relative) {
                    self.force_full_scan = true;
                }
                Ok(true)
            }
            AncestorState::MissingOrSymlink(ancestor_rel) => {
                #[cfg(not(windows))]
                if self.ancestor_alias_requires_full(&ancestor_rel) {
                    self.force_full_scan = true;
                    return Ok(false);
                }
                let ancestor_norm = ancestor_rel.to_string_lossy().replace('\\', "/");
                remove_entry_or_subtree(&mut self.entries, &ancestor_norm);
                Ok(false)
            }
            AncestorState::ReplacedByFile => {
                self.force_full_scan = true;
                Ok(false)
            }
        }
    }

    #[cfg(not(windows))]
    fn ancestor_alias_requires_full(&mut self, relative: &Path) -> bool {
        !self.force_full_scan
            && ancestor_dir_has_backslash_entry(&self.repository, relative, &mut self.checked_dirs)
    }

    fn probe_leaf(
        &mut self,
        full: PathBuf,
        normalized: String,
        raw: &Path,
    ) -> Result<(), RepositoryError> {
        let metadata = match fs::symlink_metadata(&full) {
            Ok(metadata) => metadata,
            Err(error) if is_missing_path_error(&error) => {
                remove_entry_or_subtree(&mut self.entries, &normalized);
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        if is_symlink_or_reparse(&metadata) {
            if symlink_escapes_root(&full, &self.repository, &self.canonical_root) {
                return Err(outside_repository_error(raw, &self.repository));
            }
            remove_entry_or_subtree(&mut self.entries, &normalized);
        } else if metadata.file_type().is_dir() {
            // Only a full inventory can reconcile nested additions and deletions.
            self.force_full_scan = true;
        } else if metadata.file_type().is_file() {
            self.probe_file(full, normalized, raw, &metadata)?;
        } else {
            remove_entry_or_subtree(&mut self.entries, &normalized);
        }
        Ok(())
    }

    fn probe_file(
        &mut self,
        full: PathBuf,
        normalized: String,
        raw: &Path,
        metadata: &fs::Metadata,
    ) -> Result<(), RepositoryError> {
        let resolved =
            fs::canonicalize(&full).map_err(|_| outside_repository_error(raw, &self.repository))?;
        #[cfg(windows)]
        {
            let canonical_rel = resolved
                .strip_prefix(&self.canonical_root)
                .map_err(|_| outside_repository_error(raw, &self.repository))?;
            let canonical_norm = canonical_rel.to_string_lossy().replace('\\', "/");
            let canonical_full = self.repository.join(canonical_rel);
            if self.policy.ignored(&canonical_full, false) || for_path(&canonical_norm).is_empty() {
                remove_entry_or_subtree(&mut self.entries, &canonical_norm);
                remove_entry_or_subtree(&mut self.entries, &normalized);
                return Ok(());
            }
            if canonical_norm != normalized {
                self.explicit_paths.insert(canonical_norm);
                self.force_full_scan = true;
                return Ok(());
            }
        }
        #[cfg(not(windows))]
        {
            if !resolved.starts_with(&self.canonical_root) {
                return Err(outside_repository_error(raw, &self.repository));
            }
            if self.policy.ignored(&full, false) || for_path(&normalized).is_empty() {
                remove_entry_or_subtree(&mut self.entries, &normalized);
                return Ok(());
            }
        }
        self.explicit_paths.insert(normalized.clone());
        if !self.force_full_scan {
            remove_subtree(&mut self.entries, &normalized);
            let stamp = file_stamp(metadata);
            self.to_hash.push((normalized, full, stamp));
        }
        Ok(())
    }

    fn finish(mut self) -> Result<SourceScan, RepositoryError> {
        let Some(previous) = self.previous.filter(|_| !self.force_full_scan) else {
            return SourceState::scan_internal(
                &self.repository,
                self.previous,
                Some(&self.explicit_paths),
                "scan.source_inventory",
            );
        };

        for (normalized, entry) in hash_files_parallel(&self.canonical_root, &self.to_hash)? {
            self.entries.insert(normalized, entry);
        }

        let mut present_languages = BTreeSet::new();
        for path in self.entries.keys() {
            present_languages.extend(for_path(path));
        }

        let pyproject_config =
            resolve_pyproject_config(&self.repository, &self.entries, Some(previous));
        let state_digest = compute_state_digest(&self.entries);
        let state = SourceState {
            recorded_at_ns: previous.recorded_at_ns,
            state_digest,
            pyproject_config,
            entries: self.entries,
        };
        let changes = inventory_changes(previous, &state);
        let clean_against_previous = changes.is_empty() && state.entries == previous.entries;
        let pyproject_config_unchanged =
            is_pyproject_modified(&changes) && previous.pyproject_config == state.pyproject_config;

        Ok(SourceScan {
            state,
            present_languages: present_languages.into_iter().collect(),
            changes,
            clean_against_previous,
            pyproject_config_unchanged,
            ambiguous_manifest: None,
        })
    }
}

fn reusable_entry(
    previous: Option<&SourceState>,
    force_rehash: Option<&BTreeSet<String>>,
    path: &str,
    stamp: Option<FileStamp>,
) -> Option<SourceStateEntry> {
    let previous = previous?;
    let stamp = stamp?;
    if force_rehash?.contains(path) || stamp.mtime_ns == 0 {
        return None;
    }
    let entry = previous.entries.get(path)?;
    (entry.stamp == stamp
        && stamp.mtime_ns.saturating_add(RACY_WINDOW_NS) <= previous.recorded_at_ns)
        .then_some(*entry)
}

fn stamp_needs_save(previous: &SourceState, path: &str, stamp: FileStamp, recorded: u128) -> bool {
    let Some(entry) = previous.entries.get(path) else {
        return true;
    };
    entry.stamp != stamp
        || (entry.stamp.mtime_ns.saturating_add(RACY_WINDOW_NS) > previous.recorded_at_ns
            && stamp.mtime_ns > 0
            && stamp.mtime_ns.saturating_add(RACY_WINDOW_NS) <= recorded)
}

fn compare_inventory(
    previous: &SourceState,
    state: &SourceState,
    needs_save: bool,
) -> (Vec<Change>, bool, bool) {
    let changes = inventory_changes(previous, state);
    let clean = changes.is_empty() && state.entries.len() == previous.entries.len() && !needs_save;
    let py_unchanged =
        is_pyproject_modified(&changes) && previous.pyproject_config == state.pyproject_config;
    (changes, clean, py_unchanged)
}

fn inventory_changes(previous: &SourceState, current: &SourceState) -> Vec<Change> {
    if previous.state_digest == current.state_digest {
        return Vec::new();
    }
    diff_entries(&previous.entries, &current.entries)
}

fn is_pyproject_modified(changes: &[Change]) -> bool {
    changes
        .iter()
        .any(|change| change.status.starts_with('M') && change.new == "pyproject.toml")
}

fn resolve_pyproject_config(
    repository: &Path,
    entries: &BTreeMap<String, SourceStateEntry>,
    previous: Option<&SourceState>,
) -> String {
    let Some(current_entry) = entries.get("pyproject.toml") else {
        return String::new();
    };
    if let Some(prev) = previous
        && prev
            .entries
            .get("pyproject.toml")
            .is_some_and(|entry| entry.content_id == current_entry.content_id)
    {
        return prev.pyproject_config.clone();
    }
    fs::read(repository.join("pyproject.toml"))
        .map(|bytes| project_analysis_config(&bytes))
        .unwrap_or_default()
}

fn hash_files_parallel(
    canonical_root: &Path,
    items: &[(String, PathBuf, Option<FileStamp>)],
) -> Result<Vec<(String, SourceStateEntry)>, RepositoryError> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let workers = thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .min(MAX_HASH_WORKERS)
        .min(items.len())
        .max(1);
    if workers == 1 || items.len() <= HASH_CHUNK_SIZE {
        return items
            .iter()
            .map(|item| hash_one(canonical_root, item))
            .collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    thread::scope(|scope| {
        let handles = (0..workers)
            .map(|_| {
                let next = &next;
                scope.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let start =
                            next.fetch_add(HASH_CHUNK_SIZE, std::sync::atomic::Ordering::Relaxed);
                        if start >= items.len() {
                            break;
                        }
                        let end = (start + HASH_CHUNK_SIZE).min(items.len());
                        for item in &items[start..end] {
                            local.push(hash_one(canonical_root, item)?);
                        }
                    }
                    Ok::<_, RepositoryError>(local)
                })
            })
            .collect::<Vec<_>>();
        let mut out = Vec::with_capacity(items.len());
        for handle in handles {
            let part = handle
                .join()
                .map_err(|_| RepositoryError::new("source hashing worker panicked"))??;
            out.extend(part);
        }
        Ok(out)
    })
}

/// Hashes a single repository file with best-effort lexical, canonical, and open-handle
/// containment checks for local non-adversarial working trees (not kernel-enforced `openat2`
/// isolation against concurrent local symlink races).
fn hash_one(
    canonical_root: &Path,
    (normalized, path, stamp): &(String, PathBuf, Option<FileStamp>),
) -> Result<(String, SourceStateEntry), RepositoryError> {
    let (mut file, opened_meta) = open_source_file(path, canonical_root)?;
    let mut bytes = Vec::with_capacity(opened_meta.len() as usize);
    file.read_to_end(&mut bytes)?;
    let actual_stamp = file_stamp(&opened_meta).or(*stamp).unwrap_or(FileStamp {
        size: bytes.len() as u64,
        mtime_ns: 0,
    });
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    Ok((
        normalized.clone(),
        SourceStateEntry {
            stamp: FileStamp {
                size: bytes.len() as u64,
                mtime_ns: actual_stamp.mtime_ns,
            },
            content_id: digest,
        },
    ))
}

fn open_source_file(
    path: &Path,
    canonical_root: &Path,
) -> Result<(fs::File, fs::Metadata), RepositoryError> {
    let pre_meta = fs::symlink_metadata(path)?;
    if is_symlink_or_reparse(&pre_meta) || !pre_meta.file_type().is_file() {
        return Err(outside_repository_error(path, canonical_root));
    }
    let resolved =
        fs::canonicalize(path).map_err(|_| outside_repository_error(path, canonical_root))?;
    if !resolved.starts_with(canonical_root) {
        return Err(outside_repository_error(path, canonical_root));
    }
    let mut open_options = fs::OpenOptions::new();
    open_options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        open_options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = open_options.open(&resolved)?;
    let opened_meta = file.metadata()?;
    if is_symlink_or_reparse(&opened_meta) || !opened_meta.file_type().is_file() {
        return Err(outside_repository_error(path, canonical_root));
    }
    #[cfg(unix)]
    validate_open_inode(path, canonical_root, &pre_meta, &opened_meta)?;
    #[cfg(windows)]
    {
        let post_resolved =
            fs::canonicalize(path).map_err(|_| outside_repository_error(path, canonical_root))?;
        if !post_resolved.starts_with(canonical_root) {
            return Err(outside_repository_error(path, canonical_root));
        }
    }

    Ok((file, opened_meta))
}

#[cfg(unix)]
fn validate_open_inode(
    path: &Path,
    canonical_root: &Path,
    pre_meta: &fs::Metadata,
    opened_meta: &fs::Metadata,
) -> Result<(), RepositoryError> {
    use std::os::unix::fs::MetadataExt;
    if pre_meta.dev() != opened_meta.dev() || pre_meta.ino() != opened_meta.ino() {
        return Err(outside_repository_error(path, canonical_root));
    }
    let post_resolved =
        fs::canonicalize(path).map_err(|_| outside_repository_error(path, canonical_root))?;
    let post_meta = fs::symlink_metadata(path)?;
    if !post_resolved.starts_with(canonical_root)
        || is_symlink_or_reparse(&post_meta)
        || post_meta.dev() != opened_meta.dev()
        || post_meta.ino() != opened_meta.ino()
    {
        return Err(outside_repository_error(path, canonical_root));
    }
    Ok(())
}

fn compute_state_digest(entries: &BTreeMap<String, SourceStateEntry>) -> String {
    let mut hasher = Sha256::new();
    for (path, entry) in entries {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(entry.content_id);
        hasher.update(b"\n");
    }
    format!("sha256:{:x}", hasher.finalize())
}

fn diff_entries(
    previous: &BTreeMap<String, SourceStateEntry>,
    current: &BTreeMap<String, SourceStateEntry>,
) -> Vec<Change> {
    let mut added: Vec<(&str, [u8; 32])> = Vec::new();
    let mut deleted: Vec<(&str, [u8; 32])> = Vec::new();
    let mut changes: Vec<Change> = Vec::new();

    for (path, cur) in current {
        match previous.get(path) {
            None => added.push((path.as_str(), cur.content_id)),
            Some(prev) if prev.content_id != cur.content_id => {
                changes.push(Change {
                    status: "M".into(),
                    old: String::new(),
                    new: path.clone(),
                });
            }
            Some(_) => {}
        }
    }
    for (path, prev) in previous {
        if !current.contains_key(path) {
            deleted.push((path.as_str(), prev.content_id));
        }
    }

    record_path_changes(&added, &deleted, &mut changes);
    changes.sort_by(|left, right| {
        left.new
            .cmp(&right.new)
            .then_with(|| left.old.cmp(&right.old))
            .then_with(|| left.status.cmp(&right.status))
    });
    changes
}

fn record_path_changes(
    added: &[(&str, [u8; 32])],
    deleted: &[(&str, [u8; 32])],
    changes: &mut Vec<Change>,
) {
    let mut paired_deleted = BTreeSet::new();
    let mut paired_added = BTreeSet::new();
    if !added.is_empty() && !deleted.is_empty() {
        let mut added_counts: HashMap<[u8; 32], usize> = HashMap::new();
        for (_, cid) in added {
            *added_counts.entry(*cid).or_default() += 1;
        }
        let mut deleted_by_cid: HashMap<[u8; 32], Vec<&str>> = HashMap::new();
        for &(path, cid) in deleted {
            deleted_by_cid.entry(cid).or_default().push(path);
        }
        for &(add_path, cid) in added {
            if added_counts.get(&cid) == Some(&1)
                && let Some(del_paths) = deleted_by_cid.get(&cid)
                && del_paths.len() == 1
            {
                let del_path = del_paths[0];
                paired_deleted.insert(del_path);
                paired_added.insert(add_path);
                changes.push(Change {
                    status: "R100".into(),
                    old: del_path.to_owned(),
                    new: add_path.to_owned(),
                });
            }
        }
    }
    for &(add_path, _) in added {
        if !paired_added.contains(add_path) {
            changes.push(Change {
                status: "A".into(),
                old: String::new(),
                new: add_path.to_owned(),
            });
        }
    }
    for &(del_path, _) in deleted {
        if !paired_deleted.contains(del_path) {
            changes.push(Change {
                status: "D".into(),
                old: del_path.to_owned(),
                new: String::new(),
            });
        }
    }
}

fn encode(state: &SourceState) -> Vec<u8> {
    let mut out = Vec::with_capacity(128 + state.entries.len() * 88);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&state.recorded_at_ns.to_le_bytes());
    write_str(&mut out, &state.state_digest);
    write_str(&mut out, &state.pyproject_config);
    out.extend_from_slice(&(state.entries.len() as u32).to_le_bytes());
    for (path, entry) in &state.entries {
        write_str(&mut out, path);
        out.extend_from_slice(&entry.stamp.size.to_le_bytes());
        out.extend_from_slice(&entry.stamp.mtime_ns.to_le_bytes());
        out.extend_from_slice(&entry.content_id);
    }
    out
}

fn decode(data: &[u8]) -> Option<SourceState> {
    let mut cursor = 0usize;
    if read_slice(data, &mut cursor, MAGIC.len())? != MAGIC {
        return None;
    }
    let recorded_at_ns = read_u128(data, &mut cursor)?;
    let state_digest = read_str(data, &mut cursor)?;
    let pyproject_config = read_str(data, &mut cursor)?;
    let count = read_u32(data, &mut cursor)? as usize;
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        let path = read_str(data, &mut cursor)?;
        let size = read_u64(data, &mut cursor)?;
        let mtime_ns = read_u128(data, &mut cursor)?;
        let slice = read_slice(data, &mut cursor, 32)?;
        let mut content_id = [0u8; 32];
        content_id.copy_from_slice(slice);
        entries.insert(
            path,
            SourceStateEntry {
                stamp: FileStamp { size, mtime_ns },
                content_id,
            },
        );
    }
    if cursor != data.len() {
        return None;
    }
    Some(SourceState {
        recorded_at_ns,
        state_digest,
        pyproject_config,
        entries,
    })
}

fn write_str(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn read_slice<'a>(data: &'a [u8], cursor: &mut usize, len: usize) -> Option<&'a [u8]> {
    let end = cursor.checked_add(len)?;
    let slice = data.get(*cursor..end)?;
    *cursor = end;
    Some(slice)
}

fn read_str(data: &[u8], cursor: &mut usize) -> Option<String> {
    let len = read_u32(data, cursor)? as usize;
    let slice = read_slice(data, cursor, len)?;
    String::from_utf8(slice.to_vec()).ok()
}

fn read_u32(data: &[u8], cursor: &mut usize) -> Option<u32> {
    let slice = read_slice(data, cursor, 4)?;
    Some(u32::from_le_bytes(slice.try_into().ok()?))
}

fn read_u64(data: &[u8], cursor: &mut usize) -> Option<u64> {
    let slice = read_slice(data, cursor, 8)?;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}

fn read_u128(data: &[u8], cursor: &mut usize) -> Option<u128> {
    let slice = read_slice(data, cursor, 16)?;
    Some(u128::from_le_bytes(slice.try_into().ok()?))
}

enum AncestorState {
    Directory,
    MissingOrSymlink(PathBuf),
    ReplacedByFile,
}

fn check_ancestors(
    repository: &Path,
    canonical_root: &Path,
    relative: &Path,
    raw: &Path,
) -> Result<AncestorState, RepositoryError> {
    let mut current = repository.to_path_buf();
    let mut current_rel = PathBuf::new();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        if components.peek().is_none() {
            break;
        }
        current.push(component.as_os_str());
        current_rel.push(component.as_os_str());
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(error) if is_missing_path_error(&error) => {
                return Ok(AncestorState::MissingOrSymlink(current_rel));
            }
            Err(error) => return Err(error.into()),
        };
        if is_symlink_or_reparse(&meta) {
            if symlink_escapes_root(&current, repository, canonical_root) {
                return Err(outside_repository_error(raw, repository));
            }
            return Ok(AncestorState::MissingOrSymlink(current_rel));
        }
        if !meta.file_type().is_dir() {
            return Ok(AncestorState::ReplacedByFile);
        }
    }
    Ok(AncestorState::Directory)
}

pub(crate) fn is_symlink_or_reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        metadata.file_type().is_symlink()
            || (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn symlink_escapes_root(link_path: &Path, repository: &Path, canonical_root: &Path) -> bool {
    match fs::canonicalize(link_path) {
        Ok(resolved) => !resolved.starts_with(canonical_root),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            dangling_target(link_path, repository, canonical_root)
                .is_none_or(|target| dangling_target_escapes(&target, canonical_root))
        }
        Err(_) => true,
    }
}

fn dangling_target(link_path: &Path, repository: &Path, canonical_root: &Path) -> Option<PathBuf> {
    let target = fs::read_link(link_path).ok()?;
    if target
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    if target.is_absolute() {
        let cleaned = crate::config::clean_path(&target);
        let relative = cleaned
            .strip_prefix(canonical_root)
            .or_else(|_| cleaned.strip_prefix(repository))
            .ok()?;
        return Some(canonical_root.join(relative));
    }
    let canonical_parent = fs::canonicalize(link_path.parent()?).ok()?;
    if !canonical_parent.starts_with(canonical_root) {
        return None;
    }
    Some(crate::config::clean_path(&canonical_parent.join(target)))
}

fn dangling_target_escapes(target: &Path, canonical_root: &Path) -> bool {
    let Ok(relative) = target.strip_prefix(canonical_root) else {
        return true;
    };
    // Fail closed if the target crosses a chained dangling link or reparse point.
    let mut current = canonical_root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(meta) if is_symlink_or_reparse(&meta) => return true,
            Ok(_) => {}
            Err(error) => return !is_missing_path_error(&error),
        }
    }
    false
}

#[cfg(not(windows))]
fn ancestor_dir_has_backslash_entry(
    repository: &Path,
    relative: &Path,
    checked: &mut BTreeSet<PathBuf>,
) -> bool {
    let mut current = repository.to_path_buf();
    let mut components = relative.components().peekable();
    loop {
        if checked.insert(current.clone())
            && let Ok(entries) = fs::read_dir(&current)
        {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().contains('\\') {
                    return true;
                }
            }
        }
        let Some(component) = components.next() else {
            break;
        };
        if components.peek().is_none() {
            break;
        }
        current.push(component.as_os_str());
        let Ok(meta) = fs::symlink_metadata(&current) else {
            break;
        };
        if is_symlink_or_reparse(&meta) || !meta.file_type().is_dir() {
            break;
        }
    }
    false
}

fn is_missing_path_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

#[cfg(windows)]
fn path_prefixes(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/')
        .map(|(i, _)| &path[..i])
        .chain(std::iter::once(path))
}

// Index original file and directory spellings once per batch, only on a lookup miss.
#[cfg(windows)]
fn folded_paths(entries: &BTreeMap<String, SourceStateEntry>) -> HashMap<String, &str> {
    let mut paths = HashMap::with_capacity(entries.len());
    for key in entries.keys() {
        for path in path_prefixes(key) {
            // Distinct spellings can coexist on case-sensitive Windows volumes.
            paths
                .entry(path.to_lowercase())
                .and_modify(|old| {
                    if *old != path {
                        *old = "";
                    }
                })
                .or_insert(path);
        }
    }
    paths
}

fn remove_subtree(entries: &mut BTreeMap<String, SourceStateEntry>, normalized: &str) {
    let prefix = format!("{normalized}/");
    let descendants = entries
        .range(prefix.clone()..)
        .take_while(|(key, _)| key.starts_with(&prefix))
        .map(|(key, _)| key.clone())
        .collect::<Vec<_>>();
    for key in descendants {
        entries.remove(&key);
    }
}

fn remove_entry_or_subtree(entries: &mut BTreeMap<String, SourceStateEntry>, normalized: &str) {
    entries.remove(normalized);
    remove_subtree(entries, normalized);
}

fn outside_repository_error(path: &Path, root: &Path) -> RepositoryError {
    RepositoryError::new(format!(
        "path {} is outside repository {}",
        path.display(),
        root.display()
    ))
}

fn absolute(path: &Path) -> Result<PathBuf, RepositoryError> {
    if path.is_absolute() {
        return Ok(crate::config::clean_path(path));
    }
    Ok(crate::config::clean_path(
        &std::env::current_dir()?.join(path),
    ))
}

fn relative_path(root: &Path, path: &Path) -> Result<PathBuf, RepositoryError> {
    let cleaned = if path.is_absolute() {
        crate::config::clean_path(path)
    } else {
        crate::config::clean_path(&root.join(path))
    };
    cleaned
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .map_err(|_| outside_repository_error(path, root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IGNORE_FILE_NAME;

    #[test]
    fn round_trip_encode_decode_preserves_source_state() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "src/a.py".into(),
            SourceStateEntry {
                stamp: FileStamp {
                    size: 42,
                    mtime_ns: 1_700_000_000_000_000_000,
                },
                content_id: [0xAB; 32],
            },
        );
        let state = SourceState {
            recorded_at_ns: 1_700_000_005_000_000_000,
            state_digest: compute_state_digest(&entries),
            pyproject_config: "[project]\nname = \"demo\"\n".into(),
            entries,
        };
        let encoded = encode(&state);
        let decoded = decode(&encoded).expect("decode source state");
        assert_eq!(decoded, state);
    }

    #[test]
    fn diff_detects_add_modify_delete_and_unique_rename() {
        let mut prev = BTreeMap::new();
        prev.insert(
            "keep.py".into(),
            SourceStateEntry {
                stamp: FileStamp {
                    size: 1,
                    mtime_ns: 1,
                },
                content_id: [1; 32],
            },
        );
        prev.insert(
            "mod.py".into(),
            SourceStateEntry {
                stamp: FileStamp {
                    size: 1,
                    mtime_ns: 1,
                },
                content_id: [2; 32],
            },
        );
        prev.insert(
            "old_name.py".into(),
            SourceStateEntry {
                stamp: FileStamp {
                    size: 1,
                    mtime_ns: 1,
                },
                content_id: [3; 32],
            },
        );
        prev.insert(
            "gone.py".into(),
            SourceStateEntry {
                stamp: FileStamp {
                    size: 1,
                    mtime_ns: 1,
                },
                content_id: [4; 32],
            },
        );

        let mut cur = BTreeMap::new();
        cur.insert("keep.py".into(), prev["keep.py"]);
        cur.insert(
            "mod.py".into(),
            SourceStateEntry {
                stamp: FileStamp {
                    size: 2,
                    mtime_ns: 2,
                },
                content_id: [20; 32],
            },
        );
        cur.insert("new_name.py".into(), prev["old_name.py"]);
        cur.insert(
            "added.py".into(),
            SourceStateEntry {
                stamp: FileStamp {
                    size: 3,
                    mtime_ns: 3,
                },
                content_id: [5; 32],
            },
        );

        let changes = diff_entries(&prev, &cur);
        assert!(changes.contains(&Change {
            status: "M".into(),
            old: String::new(),
            new: "mod.py".into(),
        }));
        assert!(changes.contains(&Change {
            status: "R100".into(),
            old: "old_name.py".into(),
            new: "new_name.py".into(),
        }));
        assert!(changes.contains(&Change {
            status: "A".into(),
            old: String::new(),
            new: "added.py".into(),
        }));
        assert!(changes.contains(&Change {
            status: "D".into(),
            old: "gone.py".into(),
            new: String::new(),
        }));
        assert_eq!(changes.len(), 4);
    }

    fn temp_repo(label: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "lexicon-source-state-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scan_graduates_racy_entries_and_persists_stamp_updates() {
        use std::time::{Duration, SystemTime};

        let repo = temp_repo("racy-graduation");
        let file = repo.join("app.py");
        fs::write(&file, "def main():\n    return 1\n").unwrap();

        // Backdate app.py deterministically past RACY_WINDOW_NS so graduation is unconditional.
        let backdated = SystemTime::now() - Duration::from_secs(10);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(backdated)
            .unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();
        let entry = initial.state.entries["app.py"];
        assert!(
            entry.stamp.mtime_ns.saturating_add(RACY_WINDOW_NS) <= initial.state.recorded_at_ns
        );

        // Stamp mismatch with unchanged bytes must mark clean_against_previous = false
        // so direct_scan persists the refreshed stamp.
        let mut stale_stamp = initial.state.clone();
        let mut old_entry = entry;
        old_entry.stamp.mtime_ns = entry.stamp.mtime_ns.saturating_sub(RACY_WINDOW_NS);
        stale_stamp.entries.insert("app.py".into(), old_entry);
        stale_stamp.state_digest = compute_state_digest(&stale_stamp.entries);

        let refreshed = SourceState::scan(&repo, Some(&stale_stamp)).unwrap();
        assert!(refreshed.changes.is_empty());
        assert!(!refreshed.clean_against_previous);

        // Previous recorded_at_ns inside the racy window with matching stamp on a backdated file
        // MUST graduate and request a state save.
        let mut racy_previous = refreshed.state.clone();
        racy_previous.recorded_at_ns = entry.stamp.mtime_ns;
        let graduated = SourceState::scan(&repo, Some(&racy_previous)).unwrap();
        assert!(graduated.changes.is_empty());
        assert!(!graduated.clean_against_previous);

        // Once recorded_at_ns is safely past mtime + RACY_WINDOW_NS, scan skips hashing
        // and reports clean_against_previous = true.
        let clean = SourceState::scan(&repo, Some(&graduated.state)).unwrap();
        assert!(clean.changes.is_empty());
        assert!(clean.clean_against_previous);

        // A freshly written file still inside the racy window must NOT trigger redundant saves
        // when its stamp already matches.
        let fresh = repo.join("fresh.py");
        fs::write(&fresh, "def fresh():\n    return 2\n").unwrap();
        let fresh_initial = SourceState::scan(&repo, None).unwrap();
        let fresh_entry = fresh_initial.state.entries["fresh.py"];
        if fresh_entry.stamp.mtime_ns.saturating_add(RACY_WINDOW_NS)
            > fresh_initial.state.recorded_at_ns
        {
            let repeat = SourceState::scan(&repo, Some(&fresh_initial.state)).unwrap();
            assert!(repeat.changes.is_empty());
            if fresh_entry.stamp.mtime_ns.saturating_add(RACY_WINDOW_NS)
                > repeat.state.recorded_at_ns
            {
                assert!(repeat.clean_against_previous);
            }
        }

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn scan_disables_stat_reuse_and_persists_on_clock_rollback() {
        use std::time::{Duration, SystemTime};

        let repo = temp_repo("clock-rollback");
        let file = repo.join("app.py");
        fs::write(&file, "def main():\n    return 1\n").unwrap();
        let mtime = SystemTime::now() - Duration::from_secs(10);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();
        let mut future_state = initial.state.clone();
        future_state.recorded_at_ns = now_ns().saturating_add(60_000_000_000);

        // Unchanged bytes under clock rollback must still force state persistence to reset
        // recorded_at_ns.
        let unchanged = SourceState::scan(&repo, Some(&future_state)).unwrap();
        assert!(unchanged.changes.is_empty());
        assert!(!unchanged.clean_against_previous);
        assert!(unchanged.state.recorded_at_ns < future_state.recorded_at_ns);

        // Same-size, same-mtime edit under clock rollback must be detected via re-hashing.
        fs::write(&file, "def main():\n    return 2\n").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        let detected = SourceState::scan(&repo, Some(&future_state)).unwrap();
        assert_eq!(detected.changes.len(), 1);
        assert_eq!(detected.changes[0].status, "M");
        assert_eq!(detected.changes[0].new, "app.py");
        assert!(!detected.clean_against_previous);

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn scan_paths_hashes_explicitly_notified_file_even_with_matching_stamp() {
        use std::time::{Duration, SystemTime};

        let repo = temp_repo("targeted-hash");
        let file = repo.join("app.py");
        fs::write(&file, "def main():\n    return 1\n").unwrap();
        let mtime = SystemTime::now() - Duration::from_secs(10);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();

        // Same-size edit with restored mtime on a settled file must still be hashed when
        // explicitly passed to scan_paths.
        fs::write(&file, "def main():\n    return 2\n").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        let targeted =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from("app.py")])
                .unwrap();
        assert_eq!(targeted.changes.len(), 1);
        assert_eq!(targeted.changes[0].status, "M");
        assert_eq!(targeted.changes[0].new, "app.py");
        assert!(!targeted.clean_against_previous);

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn scan_paths_rejects_external_symlink_or_junction_ancestor() {
        let root = temp_repo("external-link");
        let repo = root.join("repo");
        let outside = root.join("outside");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(repo.join("app.py"), "x = 1\n").unwrap();
        fs::write(outside.join("secret.py"), "secret = 42\n").unwrap();

        let link = repo.join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        #[cfg(windows)]
        {
            let output = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "failed to create directory junction"
            );
        }

        let initial = SourceState::scan(&repo, None).unwrap();
        for target in ["link/secret.py", "link"] {
            let path = PathBuf::from(target);
            let err =
                SourceState::scan_paths(&repo, Some(&initial.state), std::slice::from_ref(&path))
                    .unwrap_err();
            let recovering = SourceState::scan_paths(&repo, None, &[path]).unwrap_err();
            assert!(recovering.to_string().contains("outside repository"));
            assert!(
                err.to_string().contains("outside repository"),
                "expected outside-repository error for {target}, got: {err}"
            );
        }

        #[cfg(windows)]
        let _ = fs::remove_dir(&link);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_paths_prunes_descendants_when_directory_replaced_by_file() {
        let repo = temp_repo("dir-to-file");
        fs::create_dir_all(repo.join("pkg.py")).unwrap();
        fs::write(repo.join("pkg.py/a.py"), "x = 1\n").unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();
        assert!(initial.state.entries.contains_key("pkg.py/a.py"));

        fs::remove_dir_all(repo.join("pkg.py")).unwrap();
        fs::write(repo.join("pkg.py"), "y = 2\n").unwrap();

        for order in [
            [PathBuf::from("pkg.py"), PathBuf::from("pkg.py/a.py")],
            [PathBuf::from("pkg.py/a.py"), PathBuf::from("pkg.py")],
        ] {
            let scan = SourceState::scan_paths(&repo, Some(&initial.state), &order).unwrap();
            let keys: Vec<&String> = scan.state.entries.keys().collect();
            assert_eq!(keys, vec!["pkg.py"]);
        }

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn scan_paths_reconciles_file_replaced_by_directory_from_child_event() {
        let repo = temp_repo("file-to-dir");
        let pkg = repo.join("pkg.py");
        fs::write(&pkg, "old = 1\n").unwrap();
        let initial = SourceState::scan(&repo, None).unwrap();
        fs::remove_file(&pkg).unwrap();
        fs::create_dir(&pkg).unwrap();
        fs::write(pkg.join("child.py"), "new = 2\n").unwrap();
        fs::write(pkg.join("sibling.py"), "other = 3\n").unwrap();
        let full = SourceState::scan(&repo, Some(&initial.state)).unwrap();

        for child in [
            "pkg.py/child.py",
            "pkg.py/missing.py",
            "pkg.py/nested/missing.py",
        ] {
            let scan =
                SourceState::scan_paths(&repo, Some(&initial.state), &[child.into()]).unwrap();
            assert_eq!(scan.state.entries, full.state.entries);
            assert_eq!(scan.changes, full.changes);
        }
        fs::remove_dir_all(repo).unwrap();
    }

    #[test]
    fn scan_paths_prunes_only_descendants_in_a_mixed_batch() {
        let repo = temp_repo("prune-prefix");
        fs::create_dir_all(repo.join("pkg/nested")).unwrap();
        fs::create_dir_all(repo.join("pkg2")).unwrap();
        for path in [
            "pkg/a.py",
            "pkg/nested/b.py",
            "pkg2/c.py",
            "pkg.py",
            "keep.py",
        ] {
            fs::write(repo.join(path), "old = 1\n").unwrap();
        }
        let initial = SourceState::scan(&repo, None).unwrap();
        fs::remove_dir_all(repo.join("pkg")).unwrap();
        fs::write(repo.join("keep.py"), "new = 2\n").unwrap();
        let full = SourceState::scan(&repo, Some(&initial.state)).unwrap();
        // A targeted batch must leave unrelated unreported additions for reconciliation.
        fs::write(repo.join("unreported.py"), "other = 3\n").unwrap();
        let paths = ["pkg/a.py".into(), "pkg".into(), "keep.py".into()];
        let scan = SourceState::scan_paths(&repo, Some(&initial.state), &paths).unwrap();
        assert_eq!(scan.state.entries, full.state.entries);
        assert_eq!(scan.state.recorded_at_ns, initial.state.recorded_at_ns);
        fs::remove_dir_all(repo).unwrap();
    }

    #[test]
    fn scan_paths_root_directory_event_falls_back_to_full_scan() {
        let repo = temp_repo("root-fallback");
        fs::write(repo.join("a.py"), "a = 1\n").unwrap();
        let initial = SourceState::scan(&repo, None).unwrap();

        fs::write(repo.join("b.py"), "b = 2\n").unwrap();
        for root_arg in [PathBuf::from("."), repo.clone()] {
            let scan = SourceState::scan_paths(&repo, Some(&initial.state), &[root_arg]).unwrap();
            assert!(scan.state.entries.contains_key("a.py"));
            assert!(scan.state.entries.contains_key("b.py"));
        }

        let _ = fs::remove_dir_all(&repo);
    }

    #[cfg(not(windows))]
    #[test]
    fn scan_rejects_ambiguous_cargo_manifest_inventory() {
        let repo = temp_repo("manifest-conflict");
        for dir in ["fixture/bad", r"fixture\bad"] {
            fs::create_dir_all(repo.join(dir)).unwrap();
            fs::write(repo.join(dir).join("Cargo.toml"), "invalid").unwrap();
        }
        let scan = SourceState::scan(&repo, None).unwrap();
        scan.validate_manifests(&["python".into()]).unwrap();
        let err = scan.validate_manifests(&[]).unwrap_err();
        assert!(err.to_string().contains("ambiguous Cargo manifest"));
        fs::remove_dir_all(repo).unwrap();
    }

    // APFS need not accept invalid UTF-8 names.
    #[cfg(target_os = "linux")]
    #[test]
    fn targeted_manifest_scan_checks_lossy_aliases() {
        use std::os::unix::ffi::OsStrExt;

        let repo = temp_repo("targeted-manifest-conflict");
        let add = |name: &[u8]| {
            let dir = repo.join(std::ffi::OsStr::from_bytes(name));
            fs::create_dir_all(&dir).unwrap();
            let file = dir.join("Cargo.toml");
            fs::write(&file, "invalid").unwrap();
            file
        };
        add(b"bad\xfe");
        let previous = SourceState::scan(&repo, None).unwrap();
        previous.validate_manifests(&[]).unwrap();
        let alias = add(b"bad\xff");
        let scan = SourceState::scan_paths(&repo, Some(&previous.state), &[alias]).unwrap();
        assert!(scan.validate_manifests(&["rust".into()]).is_err());
        fs::remove_dir_all(repo).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn scan_paths_falls_back_when_unix_path_contains_backslash() {
        let repo = temp_repo("unix-backslash");
        fs::create_dir_all(repo.join("pkg/sub")).unwrap();
        fs::write(repo.join("pkg/sub/a.py"), "a = 1\n").unwrap();
        fs::create_dir_all(repo.join(r"pkg\sub")).unwrap();
        fs::write(repo.join(r"pkg\sub").join("b.py"), "b = 2\n").unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();
        fs::remove_dir_all(repo.join(r"pkg\sub")).unwrap();

        let targeted =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from(r"pkg\sub")])
                .unwrap();
        let full = SourceState::scan(&repo, Some(&initial.state)).unwrap();
        assert_eq!(targeted.state.entries, full.state.entries);
        assert!(targeted.state.entries.contains_key("pkg/sub/a.py"));

        // Reverse case: deleting pkg/sub while literal pkg\sub survives must not prune pkg\sub/b.py.
        fs::create_dir_all(repo.join(r"pkg\sub")).unwrap();
        fs::write(repo.join(r"pkg\sub").join("b.py"), "b = 2\n").unwrap();
        let both = SourceState::scan(&repo, None).unwrap();
        fs::remove_dir_all(repo.join("pkg/sub")).unwrap();
        let targeted_rev =
            SourceState::scan_paths(&repo, Some(&both.state), &[PathBuf::from("pkg/sub")]).unwrap();
        let full_rev = SourceState::scan(&repo, Some(&both.state)).unwrap();
        assert_eq!(targeted_rev.state.entries, full_rev.state.entries);
        assert!(targeted_rev.state.entries.contains_key("pkg/sub/b.py"));

        // Top-level deletion of pkg while literal pkg\sub survives must not prune pkg\sub/b.py.
        fs::remove_dir_all(repo.join("pkg")).unwrap();
        let targeted_top =
            SourceState::scan_paths(&repo, Some(&both.state), &[PathBuf::from("pkg")]).unwrap();
        let full_top = SourceState::scan(&repo, Some(&both.state)).unwrap();
        assert_eq!(targeted_top.state.entries, full_top.state.entries);
        assert!(targeted_top.state.entries.contains_key("pkg/sub/b.py"));

        // Replacing pkg with an unsupported regular file while literal pkg\sub survives must
        // also fall back rather than pruning pkg\sub/b.py.
        fs::write(repo.join("pkg"), "not a dir\n").unwrap();
        let targeted_file =
            SourceState::scan_paths(&repo, Some(&both.state), &[PathBuf::from("pkg")]).unwrap();
        let full_file = SourceState::scan(&repo, Some(&both.state)).unwrap();
        assert_eq!(targeted_file.state.entries, full_file.state.entries);
        assert!(targeted_file.state.entries.contains_key("pkg/sub/b.py"));
        fs::remove_file(repo.join("pkg")).unwrap();

        // Same-size, same-mtime edit inside literal pkg\sub/b.py notified via scan_paths must
        // still be detected rather than stat-skipped.
        use std::time::{Duration, SystemTime};
        let b_path = repo.join(r"pkg\sub").join("b.py");
        let mtime = SystemTime::now() - Duration::from_secs(10);
        fs::OpenOptions::new()
            .write(true)
            .open(&b_path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        let settled = SourceState::scan(&repo, None).unwrap();
        fs::write(&b_path, "b = 9\n").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&b_path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        let edited = SourceState::scan_paths(
            &repo,
            Some(&settled.state),
            &[PathBuf::from(r"pkg\sub").join("b.py")],
        )
        .unwrap();
        assert!(
            edited
                .changes
                .iter()
                .any(|c| c.status == "M" && c.new == "pkg/sub/b.py"),
            "expected M change for literal-backslash file, got: {:?}",
            edited.changes
        );

        let _ = fs::remove_dir_all(&repo);
    }

    #[cfg(windows)]
    #[test]
    fn scan_paths_windows_case_variant_pruning_and_ignore_fallback() {
        let repo = temp_repo("win-case");
        fs::create_dir_all(repo.join("Pkg")).unwrap();
        fs::write(repo.join("Pkg/a.py"), "a = 1\n").unwrap();
        fs::write(repo.join("keep.py"), "k = 1\n").unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();
        assert!(initial.state.entries.contains_key("Pkg/a.py"));

        // Deleting Pkg while notifying lowercase pkg must still prune Pkg/a.py.
        fs::remove_dir_all(repo.join("Pkg")).unwrap();
        let pruned =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from("pkg")]).unwrap();
        assert!(!pruned.state.entries.contains_key("Pkg/a.py"));
        assert!(pruned.state.entries.contains_key("keep.py"));

        // Creating a new file under Pkg (with no prior Pkg entries) and notifying lowercase
        // pkg/new.py must record the on-disk canonical casing Pkg/new.py.
        fs::create_dir_all(repo.join("Pkg")).unwrap();
        fs::write(repo.join("Pkg/new.py"), "n = 1\n").unwrap();
        let added =
            SourceState::scan_paths(&repo, Some(&pruned.state), &[PathBuf::from("pkg/new.py")])
                .unwrap();
        assert!(added.state.entries.contains_key("Pkg/new.py"));
        assert!(!added.state.entries.contains_key("pkg/new.py"));

        // Creating a new file under Target (whose lowercase matches built-in ignored dir
        // "target") and notifying lowercase target/new.py must filter using canonical on-disk
        // casing and include Target/new.py just like full discovery.
        fs::create_dir_all(repo.join("Target")).unwrap();
        fs::write(repo.join("Target/new.py"), "t = 1\n").unwrap();
        let target_added =
            SourceState::scan_paths(&repo, Some(&added.state), &[PathBuf::from("target/new.py")])
                .unwrap();
        assert!(target_added.state.entries.contains_key("Target/new.py"));

        // Uppercase .LEXICONIGNORE must still trigger ignore-file full-scan fallback.
        fs::write(repo.join(".LEXICONIGNORE"), "keep.py\n").unwrap();
        let ignored = SourceState::scan_paths(
            &repo,
            Some(&target_added.state),
            &[PathBuf::from(".LEXICONIGNORE")],
        )
        .unwrap();
        assert!(!ignored.state.entries.contains_key("keep.py"));

        let _ = fs::remove_dir_all(&repo);
    }

    #[cfg(unix)]
    #[test]
    fn scan_paths_skips_dangling_internal_symlink_and_rejects_dangling_external_symlink() {
        let root = temp_repo("dangling-links");
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("a.py"), "a = 1\n").unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();

        let internal = repo.join("dangling_internal.py");
        std::os::unix::fs::symlink(Path::new("missing_internal.py"), &internal).unwrap();
        let scan = SourceState::scan_paths(
            &repo,
            Some(&initial.state),
            &[PathBuf::from("dangling_internal.py")],
        )
        .unwrap();
        assert!(!scan.state.entries.contains_key("dangling_internal.py"));
        assert!(scan.state.entries.contains_key("a.py"));

        let external = repo.join("dangling_external.py");
        std::os::unix::fs::symlink(Path::new("../outside_missing.py"), &external).unwrap();
        let err = SourceState::scan_paths(
            &repo,
            Some(&initial.state),
            &[PathBuf::from("dangling_external.py")],
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("outside repository"),
            "expected outside-repository error for dangling external symlink, got: {err}"
        );

        // Chained dangling symlink (hop1.py -> hop2.py -> ../outside_missing.py) must fail closed.
        let hop2 = repo.join("hop2.py");
        let hop1 = repo.join("hop1.py");
        std::os::unix::fs::symlink(Path::new("../outside_missing.py"), &hop2).unwrap();
        std::os::unix::fs::symlink(Path::new("hop2.py"), &hop1).unwrap();
        let chained_err =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from("hop1.py")])
                .unwrap_err();
        assert!(
            chained_err.to_string().contains("outside repository"),
            "expected outside-repository error for chained dangling symlink, got: {chained_err}"
        );

        // Dangling symlink with parent traversal through an external directory symlink
        // (hop_parent.py -> hop/../missing.py where hop -> outside) must fail closed.
        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("hop")).unwrap();
        std::os::unix::fs::symlink(Path::new("hop/../missing.py"), repo.join("hop_parent.py"))
            .unwrap();
        let parent_err = SourceState::scan_paths(
            &repo,
            Some(&initial.state),
            &[PathBuf::from("hop_parent.py")],
        )
        .unwrap_err();
        assert!(
            parent_err.to_string().contains("outside repository"),
            "expected outside-repository error for parent-traversing dangling symlink, got: {parent_err}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_paths_batch_with_root_fallback_still_hashes_notified_file_and_validates_later_paths() {
        use std::time::{Duration, SystemTime};

        let root = temp_repo("batch-fallback");
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let file = repo.join("app.py");
        fs::write(&file, "def main():\n    return 1\n").unwrap();
        let mtime = SystemTime::now() - Duration::from_secs(10);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();

        // Modify app.py with same size & mtime and also add b.py, then pass [app.py, .].
        fs::write(&file, "def main():\n    return 2\n").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        fs::write(repo.join("b.py"), "b = 2\n").unwrap();

        let batch = SourceState::scan_paths(
            &repo,
            Some(&initial.state),
            &[PathBuf::from("app.py"), PathBuf::from(".")],
        )
        .unwrap();
        assert!(batch.state.entries.contains_key("b.py"));
        assert!(
            batch
                .changes
                .iter()
                .any(|c| c.status == "M" && c.new == "app.py"),
            "expected M change for app.py despite root fallback, got: {:?}",
            batch.changes
        );

        // Early root fallback must not bypass containment validation of later paths in the batch.
        let err = SourceState::scan_paths(
            &repo,
            Some(&initial.state),
            &[PathBuf::from("."), PathBuf::from("../outside.py")],
        )
        .unwrap_err();
        assert!(err.to_string().contains("outside repository"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_paths_prunes_all_siblings_when_ancestor_replaced_or_removed() {
        let repo = temp_repo("ancestor-prune");
        fs::create_dir_all(repo.join("pkg")).unwrap();
        fs::write(repo.join("pkg/a.py"), "a = 1\n").unwrap();
        fs::write(repo.join("pkg/b.py"), "b = 2\n").unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();
        assert!(initial.state.entries.contains_key("pkg/a.py"));
        assert!(initial.state.entries.contains_key("pkg/b.py"));

        // Removing pkg and notifying only pkg/a.py must prune pkg/b.py as well.
        fs::remove_dir_all(repo.join("pkg")).unwrap();
        let removed =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from("pkg/a.py")])
                .unwrap();
        assert!(removed.state.entries.is_empty());

        // Replacing pkg with a regular file and notifying only pkg/a.py must prune all siblings.
        fs::write(repo.join("pkg"), "not a dir\n").unwrap();
        let replaced =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from("pkg/a.py")])
                .unwrap();
        let full = SourceState::scan(&repo, Some(&initial.state)).unwrap();
        assert_eq!(replaced.state.entries, full.state.entries);
        assert!(replaced.state.entries.is_empty());

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn scan_paths_rejects_traversal_ignores_unsupported_prunes_dirs_and_preserves_timestamp() {
        let root = temp_repo("scan-paths");
        let repo = root.join("repo");
        fs::create_dir_all(repo.join("pkg")).unwrap();
        fs::write(root.join("outside.py"), "x = 1\n").unwrap();
        fs::write(repo.join("pkg/a.py"), "def a():\n    return 1\n").unwrap();
        fs::write(repo.join("pkg/b.py"), "def b():\n    return 2\n").unwrap();
        fs::write(repo.join("README.md"), "# docs\n").unwrap();

        let initial = SourceState::scan(&repo, None).unwrap();
        assert!(initial.state.entries.contains_key("pkg/a.py"));
        assert!(initial.state.entries.contains_key("pkg/b.py"));
        assert!(!initial.state.entries.contains_key("README.md"));

        // Relative traversal must be rejected.
        for escape in ["../outside.py", "../../outside.py", "pkg/../../outside.py"] {
            let err =
                SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from(escape)])
                    .unwrap_err();
            assert!(
                err.to_string().contains("outside repository"),
                "expected outside-repository error for {escape}, got: {err}"
            );
        }

        // Unsupported files must not pollute source-state-v1 and must preserve recorded_at_ns.
        let unsupported =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from("README.md")])
                .unwrap();
        assert!(!unsupported.state.entries.contains_key("README.md"));
        assert!(unsupported.changes.is_empty());
        assert!(unsupported.clean_against_previous);
        assert_eq!(
            unsupported.state.recorded_at_ns,
            initial.state.recorded_at_ns
        );

        // Deleting a directory and passing its path must prune all nested file entries.
        fs::remove_dir_all(repo.join("pkg")).unwrap();
        let pruned =
            SourceState::scan_paths(&repo, Some(&initial.state), &[PathBuf::from("pkg")]).unwrap();
        assert!(!pruned.state.entries.contains_key("pkg/a.py"));
        assert!(!pruned.state.entries.contains_key("pkg/b.py"));
        assert_eq!(pruned.changes.len(), 2);

        // Passing .lexiconignore falls back to a full scan and applies new rules.
        fs::create_dir_all(repo.join("pkg")).unwrap();
        fs::write(repo.join("pkg/a.py"), "def a():\n    return 1\n").unwrap();
        fs::write(repo.join("pkg/skip.py"), "def s():\n    return 0\n").unwrap();
        let before_ignore = SourceState::scan(&repo, None).unwrap();
        assert!(before_ignore.state.entries.contains_key("pkg/skip.py"));
        fs::write(repo.join(IGNORE_FILE_NAME), "pkg/skip.py\n").unwrap();
        let after_ignore = SourceState::scan_paths(
            &repo,
            Some(&before_ignore.state),
            &[PathBuf::from(IGNORE_FILE_NAME)],
        )
        .unwrap();
        assert!(after_ignore.state.entries.contains_key("pkg/a.py"));
        assert!(!after_ignore.state.entries.contains_key("pkg/skip.py"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn decode_rejects_overflowing_and_truncated_lengths() {
        let mut cursor = usize::MAX;
        assert!(read_slice(&[0u8; 8], &mut cursor, 1).is_none());

        let mut crafted = Vec::new();
        crafted.extend_from_slice(MAGIC);
        crafted.extend_from_slice(&0u128.to_le_bytes());
        crafted.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&crafted).is_none());
    }
}
