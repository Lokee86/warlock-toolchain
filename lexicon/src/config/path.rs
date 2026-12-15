use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

pub fn state_root(repository: &Path) -> PathBuf {
    state_root_from(repository, std::env::var_os("LEXICON_STATE_DIR").as_deref())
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

/// Ensures `path` exists and, when its ancestry includes a `.warlock` directory
/// that did not previously exist, marks `.warlock` hidden on Windows (macOS and
/// Linux hide dot-prefixed directories natively).
pub fn create_state_dir_all(path: &Path) -> std::io::Result<()> {
    let warlock_dir = path
        .ancestors()
        .find(|ancestor| ancestor.file_name() == Some(OsStr::new(".warlock")))
        .map(Path::to_path_buf);
    let warlock_existed = warlock_dir.as_ref().is_some_and(|dir| dir.exists());
    std::fs::create_dir_all(path)?;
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
}
