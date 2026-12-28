use std::ops::Deref;
use std::path::{Path, PathBuf};

use arcana_index::{Store as Index, lookup::IndexSource};

use super::{SnapshotManifest, StorageError, StoreLock};
use crate::publication::{self, Pin};

/// Resolves managed read operations. The index alone cannot select a live head.
#[derive(Debug, Clone)]
pub struct Store(Index);

pub struct PinnedIndex {
    index: Index,
    pub pin: Pin,
}

impl Deref for PinnedIndex {
    type Target = Index;
    fn deref(&self) -> &Index {
        &self.index
    }
}

impl IndexSource for Store {
    type Selection<'a> = PinnedIndex;

    fn select(&self, snapshot: &str) -> Result<PinnedIndex, StorageError> {
        self.pin(snapshot)
    }
}

impl Deref for Store {
    type Target = Index;
    fn deref(&self) -> &Index {
        &self.0
    }
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(Index::new(root))
    }

    pub fn lock(&self) -> Result<StoreLock, StorageError> {
        StoreLock::acquire(self.root())
    }

    pub fn pin(&self, snapshot: &str) -> Result<PinnedIndex, StorageError> {
        let pin = if snapshot.trim().is_empty() || snapshot.eq_ignore_ascii_case("CURRENT") {
            publication::pin(self.root(), None)
        } else {
            publication::pin_snapshot(self.root(), snapshot)
        };
        match pin {
            Ok(pin) => Ok(PinnedIndex {
                index: self.selected(&pin.snapshot_id)?,
                pin,
            }),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && !self.root().join("CURRENT").try_exists()? =>
            {
                Err(StorageError::NoCurrentSnapshot)
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn current(&self) -> Result<(String, SnapshotManifest), StorageError> {
        self.pin("CURRENT")?.current()
    }

    pub fn export(
        &self,
        snapshot: &str,
        destination: &Path,
        languages: &[String],
    ) -> Result<(), StorageError> {
        self.pin(snapshot)?.export(snapshot, destination, languages)
    }
}
