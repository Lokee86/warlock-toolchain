use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub fn state_root(repository: &Path) -> PathBuf {
    state_root_from(repository, std::env::var_os("LEXICON_STATE_DIR").as_deref())
}

pub fn config_path(repository: &Path) -> PathBuf {
    state_root(repository).join("config.json")
}

pub(crate) fn state_root_from(repository: &Path, configured: Option<&OsStr>) -> PathBuf {
    match configured {
        Some(configured) => {
            let configured = PathBuf::from(configured);
            if configured.is_absolute() {
                clean_path(&configured)
            } else {
                clean_path(&repository.join(configured))
            }
        }
        None => repository.join(".lexicon"),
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

/// Resolves `target` under `trusted_base` without following any symlink below
/// `trusted_base` (leaf included). Rejects `..` escapes outside `trusted_base`,
/// any symlink component, and any non-directory intermediate component.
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

    let parts: Vec<&OsStr> = rel
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();

    let mut cur = base.clone();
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

/// Rejects if `path` itself (or an immediate `.warlock` parent) is a symlink.
pub fn reject_symlink_path(path: &Path) -> io::Result<()> {
    for candidate in [Some(path), path.parent().filter(|p| p.file_name() == Some(OsStr::new(".warlock")))]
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
    fn state_root_matches_go_override_rules() {
        let repository = Path::new("C:/repo");
        assert_eq!(
            state_root_from(repository, None),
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
        let base = std::env::temp_dir().join(format!(
            "lexicon-safe-path-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let escape = verify_no_symlink_components(&base, Path::new("../outside"));
        assert!(escape.is_err());

        let file_path = base.join("regular-file");
        fs::write(&file_path, b"x").unwrap();
        let through_file =
            verify_no_symlink_components(&base, Path::new("regular-file/nested/state"));
        assert!(through_file.is_err());

        let valid = verify_no_symlink_components(&base, Path::new(".warlock/lexicon/LOCK"))
            .unwrap();
        assert_eq!(valid, clean_path(&base.join(".warlock/lexicon/LOCK")));

        #[cfg(unix)]
        {
            let outside = std::env::temp_dir().join(format!(
                "lexicon-safe-path-outside-{}",
                std::process::id()
            ));
            let _ = fs::create_dir_all(&outside);
            let link = base.join(".lexicon");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            let err = verify_no_symlink_components(&base, Path::new(".lexicon/LOCK"))
                .unwrap_err();
            assert!(err.to_string().contains("symlink"));
            let _ = fs::remove_dir_all(&outside);
        }

        #[cfg(windows)]
        {
            let outside = std::env::temp_dir().join(format!(
                "lexicon-safe-path-outside-{}",
                std::process::id()
            ));
            let _ = fs::create_dir_all(&outside);
            let link = base.join(".lexicon");
            if std::os::windows::fs::symlink_dir(&outside, &link).is_ok() {
                let err = verify_no_symlink_components(&base, Path::new(".lexicon/LOCK"))
                    .unwrap_err();
                assert!(err.to_string().contains("symlink"));
            }
            let _ = fs::remove_dir_all(&outside);
        }

        let _ = fs::remove_dir_all(&base);
    }
}
