use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
use std::path::Path;

use super::atomic::{read_bounded, write_atomic};
use super::definition::ConsumerDefinition;
use crate::managed::api::error::ArcanaError;
use crate::publication::state::Head;

pub const CONSUMER_STATE_VERSION: u64 = 2;

/// The delivery ID can be reused after a crash. Hooks must be idempotent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsumerSuccessState {
    pub version: u64,
    pub snapshot_id: String,
    pub generation: String,
    pub delivery_id: String,
}

impl ConsumerSuccessState {
    pub(super) fn for_delivery(
        head: &Head,
        name: &str,
        definition: &ConsumerDefinition,
    ) -> Result<Self, ArcanaError> {
        let key = serde_json::to_vec(&(
            "arcana:consumer:v2",
            name,
            &definition.command,
            &definition.args,
            definition.timeout_nanos,
            &head.generation,
        ))
        .map_err(|error| ArcanaError::new(error.to_string()))?;
        Ok(Self {
            version: CONSUMER_STATE_VERSION,
            snapshot_id: head.snapshot_id.clone(),
            generation: head.generation.clone(),
            delivery_id: format!("sha256:{:x}", Sha256::digest(&key)),
        })
    }

    pub(super) fn save(&self, path: &Path) -> Result<(), ArcanaError> {
        let mut data = serde_json::to_vec_pretty(self)
            .map_err(|error| ArcanaError::new(format!("encode consumer state: {error}")))?;
        data.push(b'\n');
        write_atomic(path, &data)
    }
}

pub(super) fn parse_receipt(path: &Path) -> io::Result<(ConsumerSuccessState, serde_json::Value)> {
    let bytes = read_bounded(path, 4096)?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let receipt = serde_json::from_value(value.clone()).map_err(io::Error::other)?;
    Ok((receipt, value))
}
