#[cfg(test)]
use arcana_index::config::verify_no_symlink_components;
pub(crate) use arcana_index::config::{clean_path, reject_symlink_path};
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};

/// Select a versioned root without consulting any historical state.
pub fn selected_state_root(repository: &Path, explicit: Option<&Path>) -> Result<PathBuf, String> {
    let environment = std::env::var_os("ARCANA_STATE_DIR").map(PathBuf::from);
    resolve(
        repository,
        explicit.or(environment.as_deref().filter(|p| !p.as_os_str().is_empty())),
    )
}

fn resolve(repository: &Path, base: Option<&Path>) -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let repository = cwd.join(repository);
    reject_symlink_path(&repository).map_err(|e| e.to_string())?;
    let repository = clean_path(&repository);
    let default = repository.join(".warlock/arcana");
    let selected = base.map_or_else(|| default.clone(), |path| cwd.join(path));
    reject_symlink_path(&selected).map_err(|e| e.to_string())?;
    let selected = clean_path(&selected);
    if selected != default {
        // Compare physical roots, including Windows drive vs verbatim paths
        // and existing short names. Missing suffixes are never created here.
        let checkout = physical_path(&repository)?;
        let candidate = physical_path(&selected)?;
        if candidate.starts_with(&checkout) || checkout.starts_with(&candidate) {
            reject_symlink_path(&default).map_err(|e| e.to_string())?;
            if candidate != physical_path(&default)? {
                return Err(
                    "select .warlock/arcana or a state directory outside the source tree".into(),
                );
            }
        }
    }
    let versioned = selected.join("v2");
    reject_symlink_path(&versioned).map_err(|e| e.to_string())?;
    Ok(versioned)
}

fn physical_path(path: &Path) -> Result<PathBuf, String> {
    for parent in path.ancestors() {
        match std::fs::canonicalize(parent) {
            Ok(root) => return Ok(root.join(path.strip_prefix(parent).expect("ancestor"))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Arcana state path has no accessible ancestor".into())
}

/// Validate the final, already versioned path supplied to facade entry points.
pub(crate) fn validated_state_root(repository: &Path, state: &Path) -> Result<PathBuf, String> {
    let parent = state
        .parent()
        .filter(|_| state.file_name() == Some(std::ffi::OsStr::new("v2")))
        .ok_or_else(|| "expected a versioned Arcana state directory ending in v2".to_owned())?;
    resolve(repository, Some(parent))
}

pub fn state_root(repository: &Path) -> PathBuf {
    // Display paths cannot authorize writes. All writers use selected_state_root.
    std::env::var_os("ARCANA_STATE_DIR")
        .filter(|path| !path.is_empty())
        .map(|path| std::env::current_dir().unwrap_or_default().join(path))
        .unwrap_or_else(|| repository.join(".warlock/arcana"))
        .join("v2")
}

pub fn writable_state_root(repository: &Path) -> Result<PathBuf, String> {
    selected_state_root(repository, None)
}

pub fn config_path(repository: &Path) -> PathBuf {
    state_root(repository).join("config.json")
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
    fn state_selection_is_versioned_and_never_probes_old_heads() {
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join(".lexicon")).unwrap();
        std::fs::create_dir_all(repo.path().join(".warlock/lexicon")).unwrap();
        assert_eq!(
            resolve(repo.path(), None).unwrap(),
            repo.path().join(".warlock/arcana/v2")
        );
        assert!(resolve(repo.path(), Some(repo.path())).is_err());
        assert!(resolve(repo.path(), Some(&repo.path().join("src"))).is_err());
        assert!(resolve(repo.path(), Some(&repo.path().join(".warlock/lexicon"))).is_err());
        let custom = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve(repo.path(), Some(custom.path())).unwrap(),
            custom.path().join("v2")
        );
    }

    #[test]
    fn canonical_checkout_and_noncanonical_state_cannot_hide_overlaps() {
        let root = tempfile::tempdir().unwrap();
        let repo = std::fs::canonicalize(root.path()).unwrap();
        assert!(resolve(&repo, Some(&root.path().join("src/cache"))).is_err());
        let default = root.path().join(".warlock/arcana");
        assert_eq!(resolve(&repo, Some(&default)).unwrap(), default.join("v2"));
        assert!(validated_state_root(&repo, &root.path().join("src/cache/v2")).is_err());
        assert!(validated_state_root(&repo, &default).is_err());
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
            verify_no_symlink_components(&base, Path::new(".warlock/arcana/v2/LOCK")).unwrap();
        assert_eq!(valid, clean_path(&base.join(".warlock/arcana/v2/LOCK")));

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
                verify_no_symlink_components(&base, Path::new(".warlock/nested/arcana/v2/LOCK"))
                    .is_err()
            );
            assert!(crate::managed::Store::new(&state).lock().is_err());
            let gap = base.join("missing/../.warlock/nested/arcana/v2");
            assert!(crate::managed::Store::new(&gap).lock().is_err());
            assert!(!base.join("missing").exists());
            assert!(super::super::state_fs::prepare_state_directory(&state).is_err());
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
