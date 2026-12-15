use std::ffi::OsStr;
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
