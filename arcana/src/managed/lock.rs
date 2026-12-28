use fs2::FileExt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use super::StorageError;

pub struct StoreLock {
    file: File,
}

impl StoreLock {
    pub(crate) fn acquire(root: &Path) -> Result<Self, StorageError> {
        // Refuse a redirected publication pointer before staging any transaction.
        crate::managed::config::reject_symlink_path(&root.join("CURRENT"))?;
        let snapshots = root.join("snapshots");
        crate::managed::config::reject_symlink_path(&snapshots)?;
        if snapshots.try_exists()? && !snapshots.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected snapshots directory",
            )
            .into());
        }
        let lock_path =
            crate::managed::config::verify_no_symlink_components(root, Path::new("LOCK"))?;
        fs::create_dir_all(root)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        match FileExt::try_lock_exclusive(&file) {
            Ok(()) => Ok(Self { file }),
            Err(error) if is_busy(&error) => Err(StorageError::Busy),
            Err(error) => Err(error.into()),
        }
    }
}

fn is_busy(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock || matches!(error.raw_os_error(), Some(32 | 33))
}

impl Drop for StoreLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}
