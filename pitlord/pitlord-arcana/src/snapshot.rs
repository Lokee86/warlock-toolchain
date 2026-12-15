use std::path::{Path, PathBuf};

use pitlord_core::PitlordError;

/// Resolves an Arcana snapshot directory from an explicit path, `ARCANA_STATE_DIR`,
/// `<repo>/.warlock/arcana/CURRENT`, or legacy `<repo>/.arcana/CURRENT`.
pub fn resolve_snapshot(repo: &Path, explicit: Option<&Path>) -> Result<PathBuf, PitlordError> {
    if let Some(path) = explicit {
        if !path.as_os_str().is_empty() {
            require_directory(path)?;
            return Ok(path.to_path_buf());
        }
    }

    let repo_root = if repo.as_os_str().is_empty() {
        Path::new(".")
    } else {
        repo
    };
    let configured = std::env::var_os("ARCANA_STATE_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    resolve_current(repo_root, configured)
}

fn resolve_current(repo_root: &Path, configured: Option<PathBuf>) -> Result<PathBuf, PitlordError> {
    // Relative paths use the same working directory as Arcana.
    let state_root = configured.unwrap_or_else(|| default_arcana_state_root(repo_root));
    let current_path = state_root.join("CURRENT");
    let raw = std::fs::read_to_string(&current_path)
        .map_err(|e| PitlordError::snapshot(format!("read Arcana CURRENT: {e}")))?;
    let identity = raw.trim();
    let Some(digest) = identity.strip_prefix("sha256:") else {
        return Err(PitlordError::snapshot(format!(
            "invalid Arcana CURRENT identity \"{identity}\""
        )));
    };
    if digest.is_empty() || digest.contains('/') || digest.contains('\\') || digest.contains("..") {
        return Err(PitlordError::snapshot(format!(
            "invalid Arcana CURRENT identity \"{identity}\""
        )));
    }
    let snapshot_dir = state_root.join("snapshots").join(digest);
    require_directory(&snapshot_dir)?;
    Ok(snapshot_dir)
}

fn default_arcana_state_root(repo_root: &Path) -> PathBuf {
    let warlock = repo_root.join(".warlock").join("arcana");
    if warlock.exists() {
        return warlock;
    }
    let legacy = repo_root.join(".arcana");
    if legacy.exists() {
        return legacy;
    }
    warlock
}

fn require_directory(path: &Path) -> Result<(), PitlordError> {
    let meta = std::fs::metadata(path).map_err(|e| {
        PitlordError::snapshot(format!("open Arcana snapshot \"{}\": {e}", path.display()))
    })?;
    if !meta.is_dir() {
        return Err(PitlordError::snapshot(format!(
            "Arcana snapshot \"{}\" is not a directory",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_current_sha256_snapshot() {
        let dir =
            std::env::temp_dir().join(format!("pitlord-snapshot-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let snap = dir.join(".arcana").join("snapshots").join("abcd1234");
        std::fs::create_dir_all(&snap).unwrap();
        std::fs::write(dir.join(".arcana").join("CURRENT"), "sha256:abcd1234\n").unwrap();

        let resolved = resolve_current(&dir, None).unwrap();
        assert_eq!(resolved, snap);

        let explicit = resolve_snapshot(&dir, Some(&snap)).unwrap();
        assert_eq!(explicit, snap);

        std::fs::write(dir.join(".arcana").join("CURRENT"), "bad-id\n").unwrap();
        let err = resolve_current(&dir, None).unwrap_err().to_string();
        assert!(err.contains("invalid Arcana CURRENT identity"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefers_warlock_arcana_directory_over_legacy() {
        let dir = std::env::temp_dir().join(format!(
            "pitlord-snapshot-warlock-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let legacy_snap = dir.join(".arcana").join("snapshots").join("11111111");
        std::fs::create_dir_all(&legacy_snap).unwrap();
        std::fs::write(dir.join(".arcana").join("CURRENT"), "sha256:11111111\n").unwrap();

        let warlock_snap = dir
            .join(".warlock")
            .join("arcana")
            .join("snapshots")
            .join("22222222");
        std::fs::create_dir_all(&warlock_snap).unwrap();
        std::fs::write(
            dir.join(".warlock").join("arcana").join("CURRENT"),
            "sha256:22222222\n",
        )
        .unwrap();

        let resolved = resolve_current(&dir, None).unwrap();
        assert_eq!(resolved, warlock_snap);
        assert_eq!(
            resolve_current(&dir, Some(dir.join(".arcana"))).unwrap(),
            legacy_snap
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
