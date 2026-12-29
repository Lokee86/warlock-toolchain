//! Immutable analysis settings and filesystem validation shared with Arcana.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub const CONFIG_VERSION: u64 = 1;
pub const ANALYSIS_CONFIG_ID: &str =
    "sha256:3eed35c601d346d8b9ebeef46b5e98e5e6307192a8b7676d56cf148f4034ca8a";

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

/// Resolve a child of a user-selected base. Parent components in the base
/// allow explicit locations like ../state, never in an untrusted child.
pub fn verify_no_symlink_components(base: &Path, target: &Path) -> io::Result<PathBuf> {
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
        if is_redirected(&meta) {
            #[cfg(target_os = "macos")]
            if parts.peek().is_some() && is_system_temp_alias(&current, part)? {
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

#[cfg(target_os = "macos")]
fn is_system_temp_alias(path: &Path, part: Component<'_>) -> io::Result<bool> {
    // macOS exposes its system temporary directories through these aliases.
    Ok((path == Path::new("/var") || path == Path::new("/tmp"))
        && fs::canonicalize(path)? == Path::new("/private").join(part.as_os_str()))
}

pub(crate) fn is_redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}
