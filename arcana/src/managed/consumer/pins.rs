use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use super::{CONSUMER_STATE_VERSION, ConsumerSuccessState};
use crate::managed::{StorageError, config, validate_sha256_id};

#[derive(Default)]
pub(in crate::managed) struct Protected {
    pub snapshots: BTreeSet<String>,
    pub generations: BTreeSet<String>,
}

/// Each receipt pins both identities. A malformed or stale receipt must block
/// deletion, otherwise a pending external delivery could lose its input.
pub(in crate::managed) fn protected(root: &Path) -> Result<Protected, StorageError> {
    let mut result = Protected::default();
    for dir in ["consumer-state", "consumer-pending"] {
        let directory = root.join(dir);
        config::reject_symlink_path(&directory)?;
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let receipt = read_receipt(root, &path)?;
            result.snapshots.insert(receipt.snapshot_id);
            result.generations.insert(receipt.generation);
        }
    }
    Ok(result)
}

fn read_receipt(root: &Path, path: &Path) -> Result<ConsumerSuccessState, StorageError> {
    let invalid =
        || StorageError::Operation(format!("invalid Arcana consumer pin {}", path.display()));
    let (receipt, _) = parse_receipt(path).map_err(|_| invalid())?;
    if receipt.version != CONSUMER_STATE_VERSION
        || [
            &receipt.delivery_id,
            &receipt.snapshot_id,
            &receipt.generation,
        ]
        .iter()
        .any(|id| validate_sha256_id(id).is_err())
        || crate::publication::generation_snapshot(root, &receipt.generation)?
            != receipt.snapshot_id
    {
        return Err(invalid());
    }
    Ok(receipt)
}

pub(super) fn parse_receipt(path: &Path) -> io::Result<(ConsumerSuccessState, serde_json::Value)> {
    let bytes = super::atomic::read_bounded(path, 4096)?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let receipt = serde_json::from_value(value.clone()).map_err(io::Error::other)?;
    Ok((receipt, value))
}
