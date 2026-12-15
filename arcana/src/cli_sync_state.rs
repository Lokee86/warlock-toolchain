use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use atomicwrites::replace_atomic;
use fs2::FileExt;

/// Resolve a child of a user-selected base. Parent components in the base
/// allow explicit locations like ../state, never in an untrusted child.
pub(crate) fn verify_no_symlink_components(base: &Path, target: &Path) -> io::Result<PathBuf> {
    let relative = if target.is_absolute() {
        target.strip_prefix(base).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "state path outside trusted base",
            )
        })?
    } else {
        target
    };
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid child of state directory",
        ));
    }
    let path = base.join(relative);
    reject_symlink_path(&path)?;
    Ok(path)
}

/// Walk the original components, including the selected root, before writes.
/// This assumes that other processes do not replace directories mid-operation.
pub(crate) fn reject_symlink_path(path: &Path) -> io::Result<()> {
    // Check syntax even below the first missing directory.
    #[cfg(windows)]
    if path.components().any(|part| {
        matches!(part, Component::Normal(name)
        if name.to_string_lossy().contains(':'))
    }) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid state path component",
        ));
    }
    let mut current = PathBuf::new();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        current.push(part.as_os_str());
        let Component::Normal(_) = part else { continue };
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // A later ".." could re-enter an existing subtree after mkdir.
                // Its redirected components cannot be inspected through this gap.
                if parts.any(|part| part == Component::ParentDir) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "parent traversal after missing directory: {}",
                            current.display()
                        ),
                    ));
                }
                break;
            }
            Err(error) => return Err(error),
        };
        #[cfg(windows)]
        let redirected = {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        };
        #[cfg(not(windows))]
        let redirected = meta.file_type().is_symlink();
        if redirected {
            // macOS exposes its system temporary directories through these aliases.
            #[cfg(target_os = "macos")]
            if parts.peek().is_some()
                && (current == Path::new("/var") || current == Path::new("/tmp"))
                && fs::canonicalize(&current)? == Path::new("/private").join(part.as_os_str())
            {
                continue;
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "refusing to write through symlink or reparse point: {}",
                    current.display()
                ),
            ));
        }
        if parts.peek().is_some() && !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("non-directory in state path: {}", current.display()),
            ));
        }
    }
    Ok(())
}

pub struct SyncLock {
    file: File,
}

impl SyncLock {
    pub fn acquire(state: &Path) -> io::Result<Self> {
        let lock_path = verify_no_symlink_components(state, Path::new("LOCK"))?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        file.try_lock_exclusive().map_err(|error| {
            io::Error::new(error.kind(), format!("Arcana state is busy: {error}"))
        })?;
        Ok(Self { file })
    }
}

impl Drop for SyncLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    reject_symlink_path(path)?;
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace_atomic(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{SyncLock, replace_file};

    #[test]
    fn serializes_state_writers() {
        let directory = TestDirectory::new();
        let first = SyncLock::acquire(&directory.path).unwrap();
        assert!(SyncLock::acquire(&directory.path).is_err());
        drop(first);
        SyncLock::acquire(&directory.path).unwrap();
    }

    #[test]
    fn atomically_replaces_existing_file() {
        let directory = TestDirectory::new();
        let path = directory.path.join("CURRENT");
        fs::write(&path, b"old\n").unwrap();
        replace_file(&path, b"new\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new\n");
    }

    #[test]
    fn refuses_paths_escaping_trusted_base_or_traversing_regular_files() {
        let directory = TestDirectory::new();
        assert!(
            super::verify_no_symlink_components(&directory.path, Path::new("../escape")).is_err()
        );
        #[cfg(windows)]
        assert!(super::reject_symlink_path(&directory.path.join("missing/file:stream")).is_err());
        let regular = directory.path.join("not-a-dir");
        fs::write(&regular, b"x").unwrap();
        assert!(
            super::verify_no_symlink_components(&directory.path, Path::new("not-a-dir/LOCK"))
                .is_err()
        );
    }

    #[test]
    fn keeps_unowned_temporary_files_on_collision() {
        let directory = TestDirectory::new();
        let path = directory.path.join("CURRENT");
        let temp = path.with_extension(format!("tmp-{}", std::process::id()));
        fs::write(&temp, b"other writer").unwrap();
        assert!(replace_file(&path, b"new").is_err());
        assert_eq!(fs::read(temp).unwrap(), b"other writer");
    }

    #[test]
    fn validates_the_actual_snapshot_under_relative_state() {
        let state = Path::new("../state");
        let digest = "a".repeat(64);
        let output =
            crate::cli_sync::snapshot_directory(state, &format!("sha256:{digest}")).unwrap();
        assert_eq!(output, state.join("snapshots").join(digest));
    }

    #[test]
    #[cfg(any(unix, windows))]
    fn refuses_redirected_state_and_snapshot_before_writes() {
        let directory = TestDirectory::new();
        let outside = directory.path.join("outside");
        let state = directory.path.join("state");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(state.join("snapshots")).unwrap();
        let digest = "b".repeat(64);
        let link = state.join("snapshots").join(&digest);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(crate::cli_sync::snapshot_directory(&state, &format!("sha256:{digest}")).is_err());
        let gap = state
            .join("missing/../snapshots")
            .join(&digest)
            .join("arcana");
        assert!(crate::repository_state::prepare(&gap, &state).is_err());
        assert!(!state.join("missing").exists());
        for path in [link.join(""), link.join("."), link.join("nested/arcana")] {
            assert!(crate::repository_state::prepare(&path, &state).is_err());
            assert!(SyncLock::acquire(&path).is_err());
        }
        assert!(replace_file(&link.join("CURRENT"), b"new").is_err());
        assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    }

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "arcana-sync-state-test-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
