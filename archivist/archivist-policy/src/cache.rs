use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::UNIX_EPOCH;

use archivist_core::diagnostics::{ArchivistError, Diagnostic};
use archivist_core::filetxn::sha256_hex;
use archivist_core::pathutil::{create_state_dir_all, reject_symlink_path};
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
        let path = state_root.join("cache").join("validation.json");
        if reject_symlink_path(&path).is_err() {
            return Self::empty(policy_fingerprint);
        }
        let Ok(bytes) = fs::read(&path) else {
            return Self::empty(policy_fingerprint);
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(cache)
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
        let cache_dir = state_root.join("cache");
        create_state_dir_all(&cache_dir)?;
        let path = cache_dir.join("validation.json");
        reject_symlink_path(&path)?;
        let encoded = serde_json::to_vec_pretty(self)
            .map_err(|e| ArchivistError::InvalidConfig(e.to_string()))?;
        atomicwrites::AtomicFile::new(&path, atomicwrites::AllowOverwrite)
            .write(|file| file.write_all(&encoded))
            .map_err(|err| std::io::Error::other(err.to_string()))?;
        Ok(())
    }
}
