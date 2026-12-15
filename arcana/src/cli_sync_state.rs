use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use atomicwrites::replace_atomic;
use fs2::FileExt;

pub fn reject_symlink_path(path: &Path) -> io::Result<()> {
    for candidate in [
        Some(path),
        path.parent()
            .filter(|parent| parent.file_name() == Some(OsStr::new(".warlock"))),
    ]
    .into_iter()
    .flatten()
    {
        match fs::symlink_metadata(candidate) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("refusing to write through symlink: {}", candidate.display()),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub fn verify_no_symlink_components(trusted_base: &Path, target: &Path) -> io::Result<PathBuf> {
    let candidate = if target.is_absolute() {
        target.to_path_buf()
    } else {
        trusted_base.join(target)
    };
    let rel = candidate.strip_prefix(trusted_base).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "refusing path outside trusted base {}: {}",
                trusted_base.display(),
                target.display()
            ),
        )
    })?;
    if rel
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "refusing path escaping trusted base {}: {}",
                trusted_base.display(),
                target.display()
            ),
        ));
    }

    let mut cur = trusted_base.to_path_buf();
    let parts: Vec<&OsStr> = rel
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();
    for (index, part) in parts.iter().enumerate() {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("refusing to write through symlink: {}", cur.display()),
                    ));
                }
                if index + 1 < parts.len() && !meta.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "refusing non-directory intermediate path: {}",
                            cur.display()
                        ),
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    Ok(candidate)
}

pub struct SyncLock {
    file: File,
}

impl SyncLock {
    pub fn acquire(state: &Path) -> io::Result<Self> {
        reject_symlink_path(state)?;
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
    if let Some(parent) = path.parent() {
        reject_symlink_path(parent)?;
    }
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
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
        let regular = directory.path.join("not-a-dir");
        fs::write(&regular, b"x").unwrap();
        assert!(
            super::verify_no_symlink_components(&directory.path, Path::new("not-a-dir/LOCK"))
                .is_err()
        );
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
