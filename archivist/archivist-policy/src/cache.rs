use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use archivist_core::diagnostics::{ArchivistError, Diagnostic};
use archivist_core::filetxn::sha256_hex;
use serde::{Deserialize, Serialize};

const CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedEntry {
    pub size: u64,
    pub mtime_secs: u64,
    pub content_sha256: String,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValidationCache {
    pub version: u32,
    pub policy_fingerprint: String,
    pub entries: BTreeMap<String, CachedEntry>,
}

impl ValidationCache {
    pub fn load(state_root: &Path, policy_fingerprint: &str) -> Self {
        match archivist_core::state::load_json::<Self>(state_root, "cache/validation.json") {
            Ok(Some(cache))
                if cache.version == CACHE_VERSION
                    && cache.policy_fingerprint == policy_fingerprint =>
            {
                cache
            }
            _ => Self::empty(policy_fingerprint),
        }
    }

    pub fn empty(policy_fingerprint: &str) -> Self {
        Self {
            version: CACHE_VERSION,
            policy_fingerprint: policy_fingerprint.to_owned(),
            entries: BTreeMap::new(),
        }
    }

    pub fn lookup(&self, rel_path: &str, abs_path: &Path) -> Option<&[Diagnostic]> {
        let meta = fs::metadata(abs_path).ok()?;
        let size = meta.len();
        let mtime_secs = meta
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs();
        let entry = self.entries.get(rel_path)?;
        (entry.size == size
            && entry.mtime_secs == mtime_secs
            && entry.content_sha256 == sha256_hex(&fs::read_to_string(abs_path).ok()?))
        .then_some(entry.diagnostics.as_slice())
    }

    pub fn record(
        &mut self,
        rel_path: &str,
        abs_path: &Path,
        text: &str,
        diagnostics: Vec<Diagnostic>,
    ) {
        let Ok(meta) = fs::metadata(abs_path) else {
            return;
        };
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.entries.insert(
            rel_path.to_owned(),
            CachedEntry {
                size: meta.len(),
                mtime_secs,
                content_sha256: sha256_hex(text),
                diagnostics,
            },
        );
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        archivist_core::state::save_json(state_root, "cache/validation.json", self)
    }
}
