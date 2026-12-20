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
            io::Error::new(
                io::ErrorKind::WouldBlock,
                format!("Archivist state lock busy: {err}"),
            )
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
/// 3. Standalone `<repo>/.archivist` if it already exists
/// 4. Default `<repo>/.warlock/archivist`
pub fn state_root(repository: &Path) -> PathBuf {
    state_root_from(
        repository,
        std::env::var_os("ARCHIVIST_STATE_DIR").as_deref(),
    )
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
            let standalone = repository.join(".archivist");
            if standalone.exists() {
                return standalone;
            }
            warlock
        }
    }
}

/// Ensures `path` exists, refusing symlinks and marking `.warlock` or `.archivist`
/// hidden on Windows when first created (macOS/Linux hide dot-prefixed dirs natively).
pub fn create_state_dir_all(path: &Path) -> io::Result<()> {
    reject_symlink_path(path)?;
    let hidden_dir = path
        .ancestors()
        .find(|ancestor| {
            matches!(
                ancestor.file_name().and_then(|n| n.to_str()),
                Some(".warlock" | ".archivist")
            )
        })
        .map(Path::to_path_buf);
    let hidden_existed = hidden_dir.as_ref().is_some_and(|dir| dir.exists());
    fs::create_dir_all(path)?;
    if let Some(dir) = hidden_dir
        && !hidden_existed
    {
        hide_directory_on_windows(&dir);
    }
    Ok(())
}

/// Ensures an in-repository Archivist state directory is ignored in `<repo>/.gitignore`.
/// Collapses nested dot-directories (e.g. `.warlock/archivist` -> `/.warlock/`),
/// adds `/.archivist/` or `/<custom>/` for standalone overrides, preserves LF/CRLF,
/// refuses symlinked `.gitignore`, and skips state directories outside `repository`.
pub fn ensure_state_dir_ignored(repository: &Path, state_root: &Path) -> io::Result<()> {
    let repo_abs = clean_path(&std::path::absolute(repository)?);
    let state_abs = clean_path(&std::path::absolute(state_root)?);
    let Ok(rel) = state_abs.strip_prefix(&repo_abs) else {
        return Ok(());
    };
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let mut value = rel_str.trim_matches('/').to_owned();
    if value.is_empty() {
        return Ok(());
    }
    if let Some((first, _)) = value.split_once('/')
        && first.starts_with('.')
    {
        value = first.to_owned();
    }
    let entry = format!("/{value}/");
    let gitignore_path = repo_abs.join(".gitignore");
    reject_symlink_path(&gitignore_path)?;
    let data = match fs::read(&gitignore_path) {
        Ok(data) => data,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err),
    };
    let normalized = String::from_utf8_lossy(&data).replace("\r\n", "\n");
    if normalized
        .lines()
        .any(|line| equivalent_gitignore_entry(line, &entry))
    {
        return Ok(());
    }
    let newline = if data.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n".as_slice()
    } else {
        b"\n".as_slice()
    };
    let mut updated = data;
    if !updated.is_empty() && !updated.ends_with(b"\n") {
        updated.extend_from_slice(newline);
    }
    updated.extend_from_slice(entry.as_bytes());
    updated.extend_from_slice(newline);
    fs::write(gitignore_path, updated)
}

fn equivalent_gitignore_entry(line: &str, entry: &str) -> bool {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
        return false;
    }
    line.trim_start_matches('/').trim_end_matches('/')
        == entry.trim().trim_start_matches('/').trim_end_matches('/')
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
    let base = clean_path(&std::path::absolute(trusted_base)?);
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

    reject_symlink_path(&candidate)?;
    Ok(candidate)
}

pub(crate) fn check_destinations<'a>(paths: impl Iterator<Item = &'a Path>) -> io::Result<()> {
    let mut targets = std::collections::BTreeSet::new();
    for path in paths {
        #[cfg(windows)]
        let key = PathBuf::from(path.to_string_lossy().to_lowercase());
        #[cfg(not(windows))]
        let key = path.to_path_buf();
        if !targets.insert(key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("duplicate destination: {}", path.display()),
            ));
        }
    }
    for path in &targets {
        if path.ancestors().skip(1).any(|p| targets.contains(p)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("file also used as a directory: {}", path.display()),
            ));
        }
    }
    Ok(())
}

pub fn reject_symlink_path(path: &Path) -> io::Result<()> {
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
