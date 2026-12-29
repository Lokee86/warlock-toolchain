//! Durable delivery intents written alongside a candidate publication.
use std::path::{Path, PathBuf};
use std::{fs, io};

use arcana_index::validate_sha256_id;
use sha2::{Digest, Sha256};

use crate::managed::api::error::ArcanaError;
use crate::publication::state::{Head, sync_directory};
use arcana_index::config::reject_symlink_path;

use super::definition::ConsumerDefinition;
use super::state::{CONSUMER_STATE_VERSION, ConsumerSuccessState, parse_receipt};

pub(super) fn pending_path(state: &Path, name: &str, generation: &str) -> PathBuf {
    state.join("consumer-pending").join(format!(
        "{}{}.json",
        super::registry::pending_prefix(name),
        generation.trim_start_matches("sha256:")
    ))
}

/// Hold the registry stable until the head commits. No consumer executes here.
pub(crate) fn prepare_intents(
    state: &Path,
    head: &Head,
    transaction: &str,
) -> Result<crate::managed::StoreLock, ArcanaError> {
    let guard = super::registry::registry_lock(state)?;
    let paths = super::registry::list_consumer_paths(state)?;
    if !paths.is_empty() {
        let directory = state.join("consumer-pending");
        reject_symlink_path(&directory)?;
        fs::create_dir_all(&directory)?;
        sync_directory(state)?;
    }
    for path in paths {
        prepare_intent(state, head, transaction, &path)?;
    }
    Ok(guard)
}

fn prepare_intent(
    state: &Path,
    head: &Head,
    transaction: &str,
    path: &Path,
) -> Result<(), ArcanaError> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| ArcanaError::new("Arcana consumer has non-UTF-8 filename"))?;
    let name = super::registry::validate_consumer_name(name)?;
    let raw = super::registry::read_definition(path)?;
    let delivery = intent_delivery(head, &name, &raw)?;
    let pending = pending_path(state, &name, &head.generation);
    super::atomic::validate_target(&pending)?;
    if pending.try_exists()? {
        return Err(ArcanaError::new(
            "consumer intent already exists for new generation",
        ));
    }
    let mut value =
        serde_json::to_value(&delivery).map_err(|error| ArcanaError::new(error.to_string()))?;
    value["transaction"] = serde_json::json!(transaction);
    let mut bytes =
        serde_json::to_vec(&value).map_err(|error| ArcanaError::new(error.to_string()))?;
    bytes.push(b'\n');
    super::atomic::write_atomic(&pending, &bytes)?;
    Ok(())
}

fn intent_delivery(
    head: &Head,
    name: &str,
    raw: &[u8],
) -> Result<ConsumerSuccessState, ArcanaError> {
    match ConsumerDefinition::parse(raw) {
        Ok(definition) => ConsumerSuccessState::for_delivery(head, name, &definition),
        Err(_) => {
            let key =
                serde_json::to_vec(&("arcana:invalid-consumer:v1", &name, &raw, &head.generation))
                    .map_err(|error| ArcanaError::new(error.to_string()))?;
            Ok(ConsumerSuccessState {
                version: CONSUMER_STATE_VERSION,
                snapshot_id: head.snapshot_id.clone(),
                generation: head.generation.clone(),
                delivery_id: format!("sha256:{:x}", Sha256::digest(key)),
            })
        }
    }
}

/// Remove only receipts created by an abandoned publication transaction.
pub(crate) fn discard_uncommitted_intents(
    state: &Path,
    generation: &str,
    snapshot: &str,
    transaction: &str,
) -> io::Result<()> {
    let _guard = super::registry::registry_lock(state).map_err(io::Error::other)?;
    let directory = state.join("consumer-pending");
    reject_symlink_path(&directory)?;
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let suffix = format!("-{}.json", generation.trim_start_matches("sha256:"));
    let mut owned = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if !matches_generation(&path, &suffix) {
            continue;
        }
        validate_intent(&path, generation, snapshot, transaction)?;
        owned.push(path);
    }
    for path in owned {
        fs::remove_file(path)?;
    }
    sync_directory(&directory)?;
    Ok(())
}

fn matches_generation(path: &Path, suffix: &str) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(suffix))
        .is_some_and(|prefix| {
            prefix.len() == 64
                && prefix
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

fn validate_intent(
    path: &Path,
    generation: &str,
    snapshot: &str,
    transaction: &str,
) -> io::Result<()> {
    let (receipt, value) = parse_receipt(path)?;
    if receipt.version != CONSUMER_STATE_VERSION
        || receipt.generation != generation
        || receipt.snapshot_id != snapshot
        || validate_sha256_id(&receipt.delivery_id).is_err()
        || value["transaction"] != transaction
    {
        return Err(io::Error::other(
            "unowned consumer intent for abandoned generation",
        ));
    }
    Ok(())
}
