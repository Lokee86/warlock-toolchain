use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};

use fs2::FileExt;

/// Exclusive process lock on `<state_root>/LOCK` (refuses symlinks).
pub struct StateLock {
    file: File,
}

impl StateLock {
    pub fn acquire(state_root: &Path) -> io::Result<Self> {
        create_state_dir_all(state_root)?;
        let lock_path = verify_no_symlink_components(state_root, Path::new("LOCK"))?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        file.try_lock_exclusive().map_err(|err| {
            io::Error::new(io::ErrorKind::WouldBlock, format!("Archivist state lock busy: {err}"))
        })?;
        Ok(Self { file })
    }
}

impl Drop for StateLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

/// Resolves the Archivist state directory for `repository`:
/// 1. `ARCHIVIST_STATE_DIR` env override (if non-empty)
/// 2. `<repo>/.warlock/archivist` if it exists
/// 3. Legacy `<repo>/.demon-docs` if it already exists
/// 4. Default `<repo>/.warlock/archivist`
pub fn state_root(repository: &Path) -> PathBuf {
    state_root_from(repository, std::env::var_os("ARCHIVIST_STATE_DIR").as_deref())
}

pub(crate) fn state_root_from(repository: &Path, configured: Option<&OsStr>) -> PathBuf {
    match configured {
        Some(configured) if !configured.is_empty() => {
            let configured = PathBuf::from(configured);
            if configured.is_absolute() {
                clean_path(&configured)
            } else {
                clean_path(&repository.join(configured))
            }
        }
        _ => {
            let warlock = repository.join(".warlock").join("archivist");
            if warlock.exists() {
                return warlock;
            }
            let legacy = repository.join(".demon-docs");
            if legacy.exists() {
                return legacy;
            }
            warlock
        }
    }
}

/// Ensures `path` exists, refusing symlinks and marking `.warlock` hidden on
/// Windows when first created (macOS/Linux hide dot-prefixed directories natively).
pub fn create_state_dir_all(path: &Path) -> io::Result<()> {
    reject_symlink_path(path)?;
    let warlock_dir = path
        .ancestors()
        .find(|ancestor| ancestor.file_name() == Some(OsStr::new(".warlock")))
        .map(Path::to_path_buf);
    let warlock_existed = warlock_dir.as_ref().is_some_and(|dir| dir.exists());
    fs::create_dir_all(path)?;
    if let Some(dir) = warlock_dir
        && !warlock_existed
    {
        hide_directory_on_windows(&dir);
    }
    Ok(())
}

#[cfg(windows)]
fn hide_directory_on_windows(dir: &Path) {
    use std::process::{Command, Stdio};
    let _ = Command::new("attrib")
        .arg("+h")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(windows))]
fn hide_directory_on_windows(_dir: &Path) {}

/// Resolves `target` under `trusted_base` without following any symlink below
/// `trusted_base` (leaf included). Rejects `..` escapes outside `trusted_base`,
/// symlink components, and non-directory intermediate components.
pub fn verify_no_symlink_components(trusted_base: &Path, target: &Path) -> io::Result<PathBuf> {
    let base = clean_path(trusted_base);
    let candidate = if target.is_absolute() {
        clean_path(target)
    } else {
        clean_path(&base.join(target))
    };
    let rel = candidate.strip_prefix(&base).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "refusing path outside trusted base {}: {}",
                base.display(),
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
                base.display(),
                target.display()
            ),
        ));
    }

    let parts: Vec<&OsStr> = rel
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();

    let mut cur = base;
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

pub fn clean_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match result.components().next_back() {
                Some(Component::Normal(_)) => {
                    result.pop();
                }
                Some(Component::RootDir) => {}
                _ => result.push(component.as_os_str()),
            },
            _ => result.push(component.as_os_str()),
        }
    }
    result
}

pub fn normalize_rel_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_owned()
}
