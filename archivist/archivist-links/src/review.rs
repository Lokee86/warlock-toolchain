use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use archivist_core::diagnostics::ArchivistError;
use archivist_core::filetxn::{AppliedReceipt, apply_updates, sha256_hex};
use archivist_core::markdown::parse_markdown;
use archivist_core::model::{DocsTree, FileUpdate};
use archivist_core::pathutil::{clean_path, create_state_dir_all, reject_symlink_path};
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
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReviewLedger {
    pub entries: Vec<UndoEntry>,
}

impl ReviewLedger {
    pub fn load(state_root: &Path) -> Self {
        let path = state_root.join("review").join("ledger.json");
        let Ok(bytes) = fs::read(&path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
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
        });
        if max_depth > 0 && self.entries.len() > max_depth {
            let excess = self.entries.len() - max_depth;
            self.entries.drain(0..excess);
        }
    }

    /// Hash-guarded undo of the most recent entry: refuses if any file was
    /// modified externally since the recorded `after_sha256`.
    pub fn undo_last(&mut self, trusted_root: &Path) -> Result<Option<UndoEntry>, ArchivistError> {
        let Some(entry) = self.entries.last().cloned() else {
            return Ok(None);
        };
        let mut restore_updates = Vec::new();
        let mut remove_paths = Vec::new();

        for backup in &entry.backups {
            let current = fs::read_to_string(&backup.path)?;
            if sha256_hex(&current) != backup.after_sha256 {
                return Err(ArchivistError::Conflict(format!(
                    "refusing undo: {} was modified after recorded transaction",
                    backup.path.display()
                )));
            }
            match &backup.before_text {
                Some(prev) => restore_updates.push(FileUpdate {
                    path: backup.path.clone(),
                    old_text: Some(current),
                    new_text: prev.clone(),
                }),
                None => remove_paths.push(backup.path.clone()),
            }
        }

        if !restore_updates.is_empty() {
            apply_updates(trusted_root, &restore_updates)?;
        }
        for path in remove_paths {
            let _ = fs::remove_file(path);
        }
        self.entries.pop();
        Ok(Some(entry))
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        let dir = state_root.join("review");
        create_state_dir_all(&dir)?;
        let path = dir.join("ledger.json");
        reject_symlink_path(&path)?;
        let encoded = serde_json::to_vec_pretty(self)
            .map_err(|e| ArchivistError::InvalidConfig(e.to_string()))?;
        let mut file = fs::File::create(&path)?;
        file.write_all(&encoded)?;
        Ok(())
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
    pub fn load(state_root: &Path) -> Self {
        let path = state_root.join("review").join("queue.json");
        let Ok(bytes) = fs::read(&path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        let dir = state_root.join("review");
        create_state_dir_all(&dir)?;
        let path = dir.join("queue.json");
        reject_symlink_path(&path)?;
        let encoded = serde_json::to_vec_pretty(self)
            .map_err(|e| ArchivistError::InvalidConfig(e.to_string()))?;
        let mut file = fs::File::create(&path)?;
        file.write_all(&encoded)?;
        Ok(())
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
