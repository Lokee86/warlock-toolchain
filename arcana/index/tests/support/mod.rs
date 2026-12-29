#[path = "../../../../lexicon/tests/support/mod.rs"]
mod directory;
pub mod interstack;
pub mod scan_adapter;
use arcana_index::SnapshotManifest;
pub use directory::TestDirectory;

#[cfg(any(unix, windows))]
#[allow(dead_code)]
pub fn redirect_directory(from: &std::path::Path, to: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, from).unwrap();
    #[cfg(windows)]
    {
        let output = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(from)
            .arg(to)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
    }
}

#[cfg(any(unix, windows))]
#[allow(dead_code)]
pub fn remove_directory_redirect(path: &std::path::Path) {
    #[cfg(unix)]
    std::fs::remove_file(path).unwrap();
    #[cfg(windows)]
    std::fs::remove_dir(path).unwrap();
}

#[allow(dead_code)]
pub fn manifest(state_commit: &str) -> SnapshotManifest {
    SnapshotManifest {
        version: 99,
        state_commit: state_commit.to_owned(),
        languages: Some(Vec::new()),
    }
}

use arcana_index::{StorageError, Store};

/// Explicit selection lives only in this test fixture, never in the filesystem.
#[allow(dead_code)]
pub trait Stage {
    fn stage(&mut self, manifest: &SnapshotManifest) -> Result<String, StorageError>;
}

impl Stage for Store {
    fn stage(&mut self, manifest: &SnapshotManifest) -> Result<String, StorageError> {
        let id = self.prepare(manifest)?;
        *self = self.selected(&id)?;
        Ok(id)
    }
}
