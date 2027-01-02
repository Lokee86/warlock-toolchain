use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use archivist_core::diagnostics::ArchivistError;
use archivist_core::filetxn::{
    AppliedReceipt, LedgerFile, REVIEW_LEDGER_REL, WriteOptions, apply_updates, sha256_hex,
};
use archivist_core::markdown::parse_markdown;
use archivist_core::model::{DocsTree, FileUpdate};
use archivist_core::pathutil::{clean_path, verify_no_symlink_components};
use serde::{Deserialize, Serialize};

use crate::validate::{collect_all_markdown_files, is_external_target};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoBackup {
    pub path: PathBuf,
    pub before_text: Option<String>,
    pub after_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoEntry {
    pub id: String,
    pub timestamp_secs: u64,
    pub description: String,
    pub backups: Vec<UndoBackup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_source: Option<(PathBuf, String)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReviewLedger {
    pub entries: Vec<UndoEntry>,
}

struct UndoPlan {
    updates: Vec<FileUpdate>,
    removals: Vec<(PathBuf, String)>,
}

impl ReviewLedger {
    pub fn load(state_root: &Path) -> Result<Self, ArchivistError> {
        Ok(archivist_core::state::load_json(state_root, REVIEW_LEDGER_REL)?.unwrap_or_default())
    }

    /// Publish a planned batch and its undo history together under the document lock.
    pub fn apply_saved(
        repo: &Path,
        config: &archivist_core::Config,
        state: &Path,
        updates: &[FileUpdate],
        description: &str,
    ) -> Result<usize, ArchivistError> {
        if updates.is_empty() {
            return Ok(0);
        }
        let (file, mut ledger) = LedgerFile::open::<Self>(state)?;
        let options = WriteOptions::from_io_config(&config.io);
        let receipts = file.commit(repo, updates, &[], &options, |receipts| {
            ledger.record(description, updates, receipts, config.review.undo_depth);
            ledger
        })?;
        Ok(receipts.len())
    }

    pub fn record(
        &mut self,
        description: impl Into<String>,
        updates: &[FileUpdate],
        receipts: &[AppliedReceipt],
        max_depth: usize,
    ) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backups = updates
            .iter()
            .zip(receipts.iter())
            .map(|(u, r)| UndoBackup {
                path: r.path.clone(),
                before_text: u.old_text.clone(),
                after_sha256: r.after_sha256.clone(),
            })
            .collect();
        self.entries.push(UndoEntry {
            id: format!("undo-{now}-{}", self.entries.len() + 1),
            timestamp_secs: now,
            description: description.into(),
            backups,
            moved_source: None,
        });
        if max_depth > 0 && self.entries.len() > max_depth {
            let excess = self.entries.len() - max_depth;
            self.entries.drain(0..excess);
        }
    }

    /// In-memory ledger only. Use `undo_saved` for persisted history.
    /// Hash-guarded undo of the most recent entry: refuses if any file was
    /// modified externally since the recorded `after_sha256`.
    pub fn undo_last(&mut self, trusted_root: &Path) -> Result<Option<UndoEntry>, ArchivistError> {
        let Some(entry) = self.entries.last() else {
            return Ok(None);
        };
        let plan = Self::plan_undo(entry, trusted_root)?;
        apply_updates(trusted_root, &plan.updates)?;
        for (path, _) in plan.removals {
            fs::remove_file(path)?;
        }
        Ok(self.entries.pop())
    }

    /// Undo under the document lock, publishing the shortened history with the edit.
    pub fn undo_saved(
        docs: &Path,
        state: &Path,
        options: &WriteOptions,
    ) -> Result<Option<UndoEntry>, ArchivistError> {
        Self::undo_saved_with(state, options, |_| docs)
    }

    pub fn undo_configured(
        repo: &Path,
        config: &archivist_core::Config,
        state: &Path,
    ) -> Result<Option<UndoEntry>, ArchivistError> {
        let docs = verify_no_symlink_components(repo, Path::new(&config.docs_root))?;
        let options = WriteOptions::from_io_config(&config.io);
        Self::undo_saved_with(state, &options, |entry| {
            if entry.moved_source.is_some() {
                return docs.as_path();
            }
            config.transaction_root(repo, &docs, entry.backups.iter().map(|b| b.path.as_path()))
        })
    }

    fn undo_saved_with<'a>(
        state: &Path,
        options: &WriteOptions,
        root_for: impl FnOnce(&UndoEntry) -> &'a Path,
    ) -> Result<Option<UndoEntry>, ArchivistError> {
        let (file, mut ledger) = LedgerFile::open::<Self>(state)?;
        let Some(entry) = ledger.entries.pop() else {
            return Ok(None);
        };
        let root = root_for(&entry);
        let plan = Self::plan_undo(&entry, root)?;
        file.commit(root, &plan.updates, &plan.removals, options, |_| ledger)?;
        Ok(Some(entry))
    }

    fn plan_undo(entry: &UndoEntry, trusted_root: &Path) -> Result<UndoPlan, ArchivistError> {
        let mut restore_updates = Vec::new();
        let mut remove_paths = Vec::new();

        if let Some((source, original)) = &entry.moved_source {
            let path = verify_no_symlink_components(trusted_root, source)?;
            if path.try_exists()? {
                // An interrupted move may already have left the source in place.
                if fs::read_to_string(&path)? != *original {
                    return Err(ArchivistError::Conflict(format!(
                        "refusing undo: {} was recreated",
                        path.display()
                    )));
                }
            } else {
                restore_updates.push(FileUpdate {
                    path,
                    old_text: None,
                    new_text: original.clone(),
                });
            }
        }
        for backup in &entry.backups {
            let path = verify_no_symlink_components(trusted_root, &backup.path)?;
            let current = fs::read_to_string(&path)?;
            if sha256_hex(&current) != backup.after_sha256 {
                return Err(ArchivistError::Conflict(format!(
                    "refusing undo: {} was modified after recorded transaction",
                    backup.path.display()
                )));
            }
            match &backup.before_text {
                Some(prev) => restore_updates.push(FileUpdate {
                    path,
                    old_text: Some(current),
                    new_text: prev.clone(),
                }),
                None => remove_paths.push((path, current)),
            }
        }

        Ok(UndoPlan {
            updates: restore_updates,
            removals: remove_paths,
        })
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        archivist_core::state::save_json(state_root, REVIEW_LEDGER_REL, self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewItem {
    pub id: String,
    pub source_file: PathBuf,
    pub line: usize,
    pub broken_target: String,
    pub candidates: Vec<PathBuf>,
    pub status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReviewQueue {
    pub items: Vec<ReviewItem>,
}

impl ReviewQueue {
    pub fn load(state_root: &Path) -> Result<Self, ArchivistError> {
        Ok(archivist_core::state::load_json(state_root, "review/queue.json")?.unwrap_or_default())
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        archivist_core::state::save_json(state_root, "review/queue.json", self)
    }

    /// Scans `tree` for broken local links with zero or multiple filename matches
    /// (which cannot be repaired deterministically) and queues them for review.
    pub fn collect_ambiguous_links(tree: &DocsTree) -> Result<Self, ArchivistError> {
        let all_docs = collect_all_markdown_files(tree);
        let mut by_name: std::collections::BTreeMap<String, Vec<PathBuf>> =
            std::collections::BTreeMap::new();
        for path in &all_docs {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                by_name
                    .entry(name.to_owned())
                    .or_default()
                    .push(clean_path(path));
            }
        }
        let mut items = Vec::new();
        for path in &all_docs {
            let text = fs::read_to_string(path)?;
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
            let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
            for link in parse_markdown(&text, stem).links {
                if is_external_target(&link.target) || link.target.is_empty() {
                    continue;
                }
                if clean_path(&parent_dir.join(&link.target)).exists() {
                    continue;
                }
                let candidates = Path::new(&link.target)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|name| by_name.get(name))
                    .cloned()
                    .unwrap_or_default();
                if candidates.len() != 1 {
                    items.push(ReviewItem {
                        id: format!("rev-{}-{}", items.len() + 1, link.line),
                        source_file: path.clone(),
                        line: link.line,
                        broken_target: link.target,
                        candidates,
                        status: "pending".into(),
                    });
                }
            }
        }
        Ok(Self { items })
    }
}

/// Relative state path where declined review decisions are persisted.
pub const DECLINED_DECISIONS_REL: &str = "review/declined.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeclinedDecision {
    pub source_file: PathBuf,
    pub raw_link: String,
    pub candidate: String,
    pub reason: String,
    pub declined_at_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeclinedDecisions {
    pub items: Vec<DeclinedDecision>,
}

impl DeclinedDecisions {
    pub fn load(state_root: &Path) -> Result<Self, ArchivistError> {
        Ok(
            archivist_core::state::load_json(state_root, DECLINED_DECISIONS_REL)?
                .unwrap_or_default(),
        )
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        archivist_core::state::save_json(state_root, DECLINED_DECISIONS_REL, self)
    }

    /// Records a declined candidate; an existing entry for the same
    /// (source file, raw link, candidate) is replaced with the new reason.
    pub fn decline(
        &mut self,
        source_file: PathBuf,
        raw_link: impl Into<String>,
        candidate: impl Into<String>,
        reason: impl Into<String>,
    ) {
        let raw_link = raw_link.into();
        let candidate = candidate.into();
        let declined_at_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.items.retain(|item| {
            !(item.source_file == source_file
                && item.raw_link == raw_link
                && item.candidate == candidate)
        });
        self.items.push(DeclinedDecision {
            source_file,
            raw_link,
            candidate,
            reason: reason.into(),
            declined_at_secs,
        });
    }

    /// Removes every declined decision matching (source file, raw link).
    /// Returns the number of entries removed.
    pub fn reconsider(&mut self, source_file: &Path, raw_link: &str) -> usize {
        let before = self.items.len();
        self.items
            .retain(|item| !(item.source_file == source_file && item.raw_link == raw_link));
        before - self.items.len()
    }

    pub fn is_declined(&self, source_file: &Path, raw_link: &str) -> bool {
        self.items
            .iter()
            .any(|item| item.source_file == source_file && item.raw_link == raw_link)
    }
}

/// Plans a `FileUpdate` that rewrites the target of the single link in
/// `source_abs` whose target equals `raw_link`. Fails closed when zero or more
/// than one link matches, or when the match cannot be rewritten in place.
pub fn plan_link_rewrite(
    source_abs: &Path,
    raw_link: &str,
    resolved_target: &str,
) -> Result<FileUpdate, ArchivistError> {
    let text = fs::read_to_string(source_abs).map_err(|err| {
        ArchivistError::Io(std::io::Error::new(
            err.kind(),
            format!("{}: {err}", source_abs.display()),
        ))
    })?;
    let stem = source_abs
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("doc");
    let parsed = parse_markdown(&text, stem);
    let matches: Vec<&archivist_core::markdown::MarkdownLink> = parsed
        .links
        .iter()
        .filter(|link| link.target == raw_link)
        .collect();
    let [link] = matches.as_slice() else {
        return Err(ArchivistError::InvalidConfig(format!(
            "expected exactly one link targeting `{raw_link}` in {}, found {}",
            source_abs.display(),
            matches.len()
        )));
    };
    let Some(offset) = link.destination_offset else {
        return Err(ArchivistError::InvalidConfig(format!(
            "link targeting `{raw_link}` in {} is reference-style and cannot be rewritten in place",
            source_abs.display()
        )));
    };
    let mut new_text = String::with_capacity(text.len() + resolved_target.len());
    new_text.push_str(&text[..offset]);
    new_text.push_str(resolved_target);
    new_text.push_str(&text[offset + link.target.len()..]);
    Ok(FileUpdate {
        path: source_abs.to_path_buf(),
        old_text: Some(text),
        new_text,
    })
}
