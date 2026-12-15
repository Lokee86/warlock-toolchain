use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub fn state_root(repository: &Path) -> PathBuf {
    state_root_from(repository, std::env::var_os("LEXICON_STATE_DIR").as_deref())
}

/// Resolve state for a standalone operation that can modify the store or
/// execute a registered command. Reading a preferred store grants no such authority.
pub fn writable_state_root(repository: &Path) -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("LEXICON_STATE_DIR").filter(|v| !v.is_empty()) {
        return Ok(state_root_from(repository, Some(&value)));
    }
    let preferred = repository.join(".warlock/lexicon");
    let legacy = repository.join(".lexicon");
    let exists = |path: &Path| {
        path.try_exists()
            .map_err(|err| format!("inspect Lexicon state {}: {err}", path.display()))
    };
    if exists(&legacy)? {
        if exists(&preferred)? {
            return Err("invalid Lexicon state selection: both .warlock/lexicon and .lexicon exist. Inspect the stores and set LEXICON_STATE_DIR to the trusted directory".into());
        }
        return Ok(legacy);
    }
    Ok(preferred)
}

pub fn config_path(repository: &Path) -> PathBuf {
    state_root(repository).join("config.json")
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
            let warlock = repository.join(".warlock").join("lexicon");
            if warlock.exists() {
                return warlock;
            }
            let legacy = repository.join(".lexicon");
            if legacy.exists() {
                return legacy;
            }
            warlock
        }
    }
}

pub(crate) fn clean_path(path: &Path) -> PathBuf {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_path_preserves_leading_parents_and_clamps_at_root() {
        assert_eq!(clean_path(Path::new("a/b/../c")), PathBuf::from("a/c"));
        assert_eq!(clean_path(Path::new("../a")), PathBuf::from("../a"));
        assert_eq!(clean_path(Path::new("../../a")), PathBuf::from("../../a"));
        assert_eq!(clean_path(Path::new("a/../../b")), PathBuf::from("../b"));
        assert_eq!(clean_path(Path::new("/../a")), PathBuf::from("/a"));
        assert_eq!(clean_path(Path::new("/a/../../b")), PathBuf::from("/b"));
        #[cfg(windows)]
        {
            assert_eq!(clean_path(Path::new(r"C:\..\a")), PathBuf::from(r"C:\a"));
            assert_eq!(
                clean_path(Path::new(r"C:\repo\..\..\outside.py")),
                PathBuf::from(r"C:\outside.py")
            );
        }
    }

    #[test]
    fn state_root_defaults_to_warlock_with_legacy_fallback_and_override() {
        let repository = Path::new("C:/nonexistent-warlock-repo-for-unit-test");
        assert_eq!(
            state_root_from(repository, None),
            repository.join(".warlock").join("lexicon")
        );
        assert_eq!(
            state_root_from(repository, Some(OsStr::new(".lexicon"))),
            repository.join(".lexicon")
        );
        assert_eq!(
            state_root_from(repository, Some(OsStr::new(".warlock/tools/lexicon"))),
            repository.join(".warlock/tools/lexicon")
        );
        let absolute = if cfg!(windows) {
            PathBuf::from("D:/lexicon-state")
        } else {
            PathBuf::from("/tmp/lexicon-state")
        };
        assert_eq!(
            state_root_from(repository, Some(absolute.as_os_str())),
            absolute
        );
    }

    #[test]
    fn verify_no_symlink_components_rejects_escape_and_non_dir_parent() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base =
            std::env::temp_dir().join(format!("lexicon-safe-path-{}-{nonce}", std::process::id()));
        fs::create_dir(&base).unwrap();
        assert!(verify_no_symlink_components(Path::new("."), Path::new("../outside")).is_err());
        assert!(
            verify_no_symlink_components(&base, &base.parent().unwrap().join("other")).is_err()
        );

        #[cfg(windows)]
        assert!(reject_symlink_path(&base.join("missing/file.json:stream.json")).is_err());
        let escape = verify_no_symlink_components(&base, Path::new("../outside"));
        assert!(escape.is_err());

        let file_path = base.join("regular-file");
        fs::write(&file_path, b"x").unwrap();
        let through_file =
            verify_no_symlink_components(&base, Path::new("regular-file/nested/state"));
        assert!(through_file.is_err());

        let valid =
            verify_no_symlink_components(&base, Path::new(".warlock/lexicon/LOCK")).unwrap();
        assert_eq!(valid, clean_path(&base.join(".warlock/lexicon/LOCK")));

        #[cfg(any(unix, windows))]
        {
            let outside = base.join("outside");
            fs::create_dir(&outside).unwrap();
            let link = base.join(".warlock");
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
            let state = link.join("nested/lexicon");
            assert!(
                verify_no_symlink_components(&base, Path::new(".warlock/nested/lexicon/LOCK"))
                    .is_err()
            );
            assert!(crate::Store::new(&state).lock().is_err());
            let gap = base.join("missing/../.warlock/nested/lexicon");
            assert!(crate::Store::new(&gap).lock().is_err());
            assert!(!base.join("missing").exists());
            assert!(crate::repository::prepare_state_directory(&base, &state).is_err());
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
            #[cfg(unix)]
            {
                fs::remove_dir(&outside).unwrap();
                assert!(reject_symlink_path(&link.join(".")).is_err());
            }
        }
        let _ = fs::remove_dir_all(&base);
    }
}
