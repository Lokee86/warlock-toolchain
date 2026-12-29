use fs2::FileExt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use arcana_index::{
    StorageError,
    config::{reject_symlink_path, verify_no_symlink_components},
};

#[derive(Debug)]
pub struct StoreLock {
    file: File,
}

impl StoreLock {
    pub(crate) fn acquire(root: &Path) -> Result<Self, StorageError> {
        // Refuse a redirected publication pointer before staging any transaction.
        reject_symlink_path(&root.join("CURRENT"))?;
        let snapshots = root.join("snapshots");
        reject_symlink_path(&snapshots)?;
        if snapshots.try_exists()? && !snapshots.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected snapshots directory",
            )
            .into());
        }
        let lock_path = verify_no_symlink_components(root, Path::new("LOCK"))?;
        fs::create_dir_all(root)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        match Self::try_exclusive(file) {
            Ok(guard) => Ok(guard),
            Err(error) if is_busy(&error) => Err(StorageError::Busy),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn try_exclusive(file: File) -> io::Result<Self> {
        FileExt::try_lock_exclusive(&file)?;
        Ok(Self { file })
    }
}

fn is_busy(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock || matches!(error.raw_os_error(), Some(32 | 33))
}

impl Drop for StoreLock {
    fn drop(&mut self) {
        // A concurrent fork can keep a duplicate descriptor alive after drop.
        let _ = FileExt::unlock(&self.file);
    }
}

#[test]
fn dropping_guard_unlocks_even_with_a_duplicate_descriptor() {
    let root = tempfile::tempdir().unwrap();
    let file = tempfile::NamedTempFile::new_in(root.path()).unwrap();
    let guard = StoreLock::try_exclusive(file.reopen().unwrap()).unwrap();
    let duplicate = guard.file.try_clone().unwrap();
    assert!(StoreLock::try_exclusive(file.reopen().unwrap()).is_err());
    drop(guard);
    let _next = StoreLock::try_exclusive(file.reopen().unwrap()).unwrap();
    drop(duplicate);
}
