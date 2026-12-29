use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use super::export::operation;
use super::store::validate_storage_id;
use super::{StorageError, Store};

pub(super) struct SnapshotFile {
    pub(super) id: String,
    modified: SystemTime,
}

pub(super) fn list_snapshots(store: &Store) -> Result<Vec<SnapshotFile>, StorageError> {
    let directory = store.root().join("snapshots");
    crate::config::reject_symlink_path(&directory)?;
    let entries = fs::read_dir(&directory)
        .map_err(|error| operation(format!("read Arcana snapshots: {error}")))?;
    let mut result = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.path().extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let stem = entry
            .path()
            .file_stem()
            .and_then(|value| value.to_str())
            .ok_or_else(|| operation("snapshot manifest filename is not UTF-8"))?
            .to_owned();
        let id = format!("sha256:{stem}");
        if validate_storage_id(&id).is_err() {
            continue;
        }
        owned_entry(&entry, false)?;
        result.push(SnapshotFile {
            id,
            modified: entry.metadata()?.modified()?,
        });
    }
    result.sort_by(|left, right| {
        right
            .modified
            .cmp(&left.modified)
            .then_with(|| left.id.cmp(&right.id))
    });
    Ok(result)
}

pub(super) fn list_objects(root: &Path) -> Result<BTreeSet<String>, StorageError> {
    crate::config::reject_symlink_path(root)?;
    let shards = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(operation(format!("read Arcana objects: {error}"))),
    };
    let mut result = BTreeSet::new();
    for shard in shards {
        let shard = shard?;
        let shard_name = shard.file_name().to_string_lossy().into_owned();
        if !valid_hex_pair(&shard_name) {
            continue;
        }
        owned_entry(&shard, true)?;
        for entry in fs::read_dir(shard.path())? {
            let entry = entry?;
            let id = format!("sha256:{shard_name}{}", entry.file_name().to_string_lossy());
            if validate_storage_id(&id).is_ok() {
                owned_entry(&entry, false)?;
                result.insert(id);
            }
        }
    }
    Ok(result)
}

fn owned_entry(entry: &fs::DirEntry, directory: bool) -> Result<(), StorageError> {
    let metadata = entry.metadata()?;
    if !crate::config::is_redirected(&metadata)
        && ((directory && metadata.is_dir()) || (!directory && metadata.is_file()))
    {
        return Ok(());
    }
    Err(operation(format!(
        "unexpected or redirected Arcana state entry: {}",
        entry.path().display()
    )))
}

fn valid_hex_pair(value: &str) -> bool {
    value.len() == 2
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(super) fn orphaned_interstack_proofs(
    store: &Store,
    preserved_facts: &BTreeSet<String>,
) -> Result<Vec<String>, StorageError> {
    let mut ids = Vec::new();
    let dir = store.root().join("interstack-proofs");
    crate::config::reject_symlink_path(&dir)?;
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(ids),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        let id = format!("sha256:{stem}");
        if crate::validate_sha256_id(&id).is_ok() {
            owned_entry(&entry, false)?;
            if !preserved_facts.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids.sort();
    Ok(ids)
}
