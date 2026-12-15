use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use atomicwrites::{AllowOverwrite, AtomicFile};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::diagnostics::ArchivistError;
use crate::model::FileUpdate;
use crate::pathutil::verify_no_symlink_components;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedReceipt {
    pub path: PathBuf,
    pub before_sha256: Option<String>,
    pub after_sha256: String,
}

/// Applies a batch of `FileUpdate`s with atomic per-file replacement under `trusted_root`:
/// 1. Validates every path stays inside `trusted_root` with zero symlink traversal.
/// 2. Verifies every file's current on-disk content matches `old_text` before writing
///    anything (hash-guarded optimistic concurrency).
/// 3. Writes each file atomically and returns SHA-256 receipts for review/undo ledgers.
pub fn apply_updates(
    trusted_root: &Path,
    updates: &[FileUpdate],
) -> Result<Vec<AppliedReceipt>, ArchivistError> {
    let mut verified: Vec<(PathBuf, Option<String>, &FileUpdate)> =
        Vec::with_capacity(updates.len());

    // Phase 1: validate paths and verify pre-images before modifying disk.
    for update in updates {
        let safe_path = verify_no_symlink_components(trusted_root, &update.path)
            .map_err(|err| ArchivistError::UnsafePath(err.to_string()))?;
        let current = match fs::read_to_string(&safe_path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        if current != update.old_text {
            return Err(ArchivistError::Conflict(format!(
                "file changed on disk before transaction commit: {}",
                safe_path.display()
            )));
        }
        let before_sha = current.as_deref().map(sha256_hex);
        verified.push((safe_path, before_sha, update));
    }

    crate::pathutil::check_destinations(verified.iter().map(|v| v.0.as_path()))?;

    // Each file is replaced atomically after validating the whole batch.
    let mut receipts = Vec::with_capacity(verified.len());
    for (safe_path, before_sha256, update) in verified {
        if let Some(parent) = safe_path.parent() {
            fs::create_dir_all(parent)?;
        }
        AtomicFile::new(&safe_path, AllowOverwrite)
            .write(|file| file.write_all(update.new_text.as_bytes()))
            .map_err(|err| ArchivistError::Io(io::Error::other(err.to_string())))?;
        receipts.push(AppliedReceipt {
            path: safe_path,
            before_sha256,
            after_sha256: sha256_hex(&update.new_text),
        });
    }
    Ok(receipts)
}

pub fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    format!("sha256:{digest:x}")
}
