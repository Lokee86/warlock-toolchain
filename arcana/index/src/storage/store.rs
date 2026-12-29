use std::path::{Path, PathBuf};

use super::binary::{ObjectView, encode_view, is_binary_object};
use super::io::{read_immutable, write_immutable};
use super::snapshot::snapshot_id_bytes;
use super::{
    FactObject, SnapshotManifest, StorageError, decode_object, encode_object, object_id,
    snapshot_bytes,
};

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
    selected: Option<String>,
}

/// Selects an index while retaining any caller-owned generation lease.
pub trait IndexSource {
    type Selection<'a>: std::ops::Deref<Target = Store>
    where
        Self: 'a;
    fn select(&self, snapshot: &str) -> Result<Self::Selection<'_>, StorageError>;
}

impl IndexSource for Store {
    type Selection<'a> = &'a Store;
    fn select(&self, _snapshot: &str) -> Result<&Store, StorageError> {
        Ok(self)
    }
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            selected: None,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Bind the index to one immutable manifest selected by the caller.
    pub fn selected(&self, id: &str) -> Result<Self, StorageError> {
        validate_storage_id(id)?;
        Ok(Self {
            root: self.root.clone(),
            selected: Some(id.to_owned()),
        })
    }

    pub fn write_object(&self, object: &FactObject) -> Result<String, StorageError> {
        let encoded = encode_object(object)?;
        self.write_encoded_object(encoded)
    }

    pub(crate) fn write_object_view(
        &self,
        object: &ObjectView<'_>,
    ) -> Result<String, StorageError> {
        let encoded = encode_view(object)?;
        self.write_encoded_object(encoded)
    }

    fn write_encoded_object(&self, encoded: Vec<u8>) -> Result<String, StorageError> {
        let id = object_id(&encoded);
        write_immutable(&self.object_path(&id), &encoded)?;
        Ok(id)
    }

    pub fn load_object(&self, id: &str) -> Result<FactObject, StorageError> {
        let bytes = self.load_verified_object_bytes(id)?;
        decode_object(&bytes)
    }

    pub fn load_node_facts(
        &self,
        id: &str,
    ) -> Result<(FactObject, Vec<crate::NodeRecord>), StorageError> {
        let bytes = self.load_verified_object_bytes(id)?;
        super::decode_node_facts(&bytes)
    }

    /// Verify and install immutable index data without advancing any pointer.
    pub fn prepare(&self, manifest: &SnapshotManifest) -> Result<String, StorageError> {
        self.verify_indexes(manifest)?;
        let canonical = snapshot_bytes(manifest)?;
        let id = snapshot_id_bytes(&canonical);
        let mut stored = canonical;
        stored.push(b'\n');
        write_immutable(&self.snapshot_path(&id), &stored)?;
        Ok(id)
    }

    pub(crate) fn verify_indexes(&self, manifest: &SnapshotManifest) -> Result<(), StorageError> {
        let mut index_ids = Vec::new();
        for entry in manifest.languages.as_deref().unwrap_or_default() {
            if entry.dependency_index_id.is_empty() {
                continue;
            }
            let root = self.validated_index(&entry.dependency_index_id, entry)?;
            index_ids.extend(
                root.files
                    .values()
                    .chain(root.nodes.values())
                    .chain(root.references.values())
                    .chain(root.unresolved.values())
                    .chain(root.shared_paths.values())
                    .cloned(),
            );
        }
        if !index_ids.is_empty() {
            let workers = index_ids
                .len()
                .min(
                    std::thread::available_parallelism()
                        .map(usize::from)
                        .unwrap_or(1),
                )
                .clamp(1, 8);
            if workers == 1 {
                for id in &index_ids {
                    let _: serde::de::IgnoredAny = self.load_index_object(id)?;
                }
            } else {
                let chunk_size = index_ids.len().div_ceil(workers);
                std::thread::scope(|scope| {
                    let handles = index_ids
                        .chunks(chunk_size)
                        .map(|chunk| {
                            scope.spawn(move || {
                                for id in chunk {
                                    let _: serde::de::IgnoredAny = self.load_index_object(id)?;
                                }
                                Ok::<(), StorageError>(())
                            })
                        })
                        .collect::<Vec<_>>();
                    for handle in handles {
                        handle.join().map_err(|_| {
                            StorageError::Operation("index verifier panicked".into())
                        })??;
                    }
                    Ok::<(), StorageError>(())
                })?;
            }
        }
        Ok(())
    }

    pub fn load_snapshot(&self, id: &str) -> Result<SnapshotManifest, StorageError> {
        validate_storage_id(id)?;
        let path = self.snapshot_path(id);
        let bytes = read_immutable(&path)?;
        let canonical = trim_ascii(&bytes);
        if snapshot_id_bytes(canonical) != id {
            return Err(StorageError::Verification(id.to_owned()));
        }
        let manifest: SnapshotManifest = serde_json::from_slice(canonical)?;
        if manifest.version != super::SNAPSHOT_VERSION {
            return Err(StorageError::UnsupportedSnapshotVersion(manifest.version));
        }
        Ok(manifest)
    }

    pub fn current(&self) -> Result<(String, SnapshotManifest), StorageError> {
        let id = self
            .selected
            .as_deref()
            .ok_or(StorageError::NoCurrentSnapshot)?;
        Ok((id.to_owned(), self.load_snapshot(id)?))
    }

    pub fn object_path(&self, id: &str) -> PathBuf {
        let hex = id.strip_prefix("sha256:").unwrap_or(id);
        if hex.len() < 3 {
            return self.root.join("objects").join(hex);
        }
        self.root.join("objects").join(&hex[..2]).join(&hex[2..])
    }

    pub fn snapshot_path(&self, id: &str) -> PathBuf {
        let hex = id.strip_prefix("sha256:").unwrap_or(id);
        self.root.join("snapshots").join(format!("{hex}.json"))
    }

    pub(crate) fn load_verified_object_bytes(&self, id: &str) -> Result<Vec<u8>, StorageError> {
        validate_storage_id(id)?;
        verify_bytes(id, read_immutable(&self.object_path(id))?)
    }

    /// Validate shared ancestors once per batch, never across requests.
    /// As with reject_symlink_path, directory components must not be replaced
    /// during a read. Recheck before accepting results, including cache hits.
    pub(crate) fn with_object_reader<T, E: From<StorageError>>(
        &self,
        read: impl FnOnce(&ObjectReader<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let root = self.root.join("objects");
        crate::config::reject_symlink_path(&root).map_err(StorageError::Io)?;
        let result = read(&ObjectReader(self))?;
        crate::config::reject_symlink_path(&root).map_err(StorageError::Io)?;
        Ok(result)
    }
}

pub(crate) struct ObjectReader<'a>(&'a Store);

impl ObjectReader<'_> {
    pub(crate) fn read(&self, id: &str) -> Result<Vec<u8>, StorageError> {
        validate_storage_id(id)?;
        verify_bytes(id, super::io::read_sharded_object(&self.0.object_path(id))?)
    }
}

fn verify_bytes(id: &str, bytes: Vec<u8>) -> Result<Vec<u8>, StorageError> {
    let canonical = if is_binary_object(&bytes) {
        bytes
    } else {
        trim_ascii(&bytes).to_vec()
    };
    if object_id(&canonical) != id {
        return Err(StorageError::Verification(id.to_owned()));
    }
    Ok(canonical)
}

pub(crate) fn trim_ascii(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map_or(start, |index| index + 1);
    &bytes[start..end]
}

pub(crate) fn validate_storage_id(id: &str) -> Result<(), StorageError> {
    crate::validate_sha256_id(id).map_err(|_| StorageError::InvalidId(id.to_owned()))
}
