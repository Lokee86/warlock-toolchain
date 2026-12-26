use std::path::{Path, PathBuf};

use arcana::lexicon::LexiconSnapshotMetadata;
use pitlord_core::PitlordError;
use sha2::{Digest, Sha256};

/// Resolves an Arcana snapshot directory from an explicit snapshot path,
/// `<repo>/.warlock/arcana/CURRENT`, or legacy `<repo>/.arcana/CURRENT`.
pub fn resolve_snapshot(repo: &Path, explicit: Option<&Path>) -> Result<PathBuf, PitlordError> {
    if let Some(path) = explicit
        && !path.as_os_str().is_empty()
    {
        require_directory(path)?;
        return Ok(path.to_path_buf());
    }

    let repo_root = if repo.as_os_str().is_empty() {
        Path::new(".")
    } else {
        repo
    };
    // Keep the policy input tied to --repo even when the shell configures another Arcana store.
    let state_root = local_store(repo_root, "arcana")?;
    resolve_current(repo_root, &state_root, None)
}

/// Check a live view pinned to a particular Arcana store. Unlike historical
/// --snapshot reads this must have a matching, verifiable source manifest.
pub fn verify_current_snapshot(repo: &Path, snapshot: &Path) -> Result<PathBuf, PitlordError> {
    let state_root = snapshot
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| PitlordError::invalid("expected an Arcana snapshots/<id> directory"))?;
    resolve_current(repo, state_root, Some(snapshot))
}

fn resolve_current(
    repo_root: &Path,
    state_root: &Path,
    expected: Option<&Path>,
) -> Result<PathBuf, PitlordError> {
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
    if expected.is_some_and(|path| path != snapshot_dir) {
        return Err(PitlordError::snapshot(
            "stale snapshot: the selected Arcana store changed. Refresh the graph.",
        ));
    }
    require_directory(&snapshot_dir)?;
    let lexicon_root = lexicon_store(repo_root, std::env::var_os("LEXICON_STATE_DIR").as_deref())?;
    let verified =
        verify_snapshot_freshness(repo_root, &lexicon_root, identity, digest, &snapshot_dir)?;
    if expected.is_some() && !verified {
        return Err(PitlordError::snapshot(
            "cannot verify indexed sources: sync Lexicon and Arcana before scanning this snapshot",
        ));
    }
    Ok(snapshot_dir)
}

fn exists(path: &Path) -> Result<bool, PitlordError> {
    path.try_exists()
        .map_err(|e| PitlordError::snapshot(format!("inspect {}: {e}", path.display())))
}

fn local_store(repo: &Path, tool: &str) -> Result<PathBuf, PitlordError> {
    let preferred = repo.join(".warlock").join(tool);
    let legacy = repo.join(format!(".{tool}"));
    if exists(&legacy)? {
        if !exists(&preferred)? {
            return Ok(legacy);
        }
        if tool == "lexicon" {
            return Err(PitlordError::snapshot(
                "both .warlock/lexicon and .lexicon exist. Set LEXICON_STATE_DIR to the trusted store",
            ));
        }
    }
    Ok(preferred)
}

fn lexicon_store(
    repo: &Path,
    configured: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, PitlordError> {
    match configured.filter(|value| !value.is_empty()) {
        Some(path) => Ok(repo.join(path)),
        None => local_store(repo, "lexicon"),
    }
}

// Legacy graph-only stores can lack a Lexicon manifest. Report that
// separately so an explicitly verified live scan cannot silently proceed.
fn verify_snapshot_freshness(
    repo_root: &Path,
    lexicon_root: &Path,
    arcana_identity: &str,
    digest: &str,
    snapshot_dir: &Path,
) -> Result<bool, PitlordError> {
    let recorded_path = snapshot_dir.join("lexicon.snapshot");
    if exists(&recorded_path)? {
        let recorded = std::fs::read_to_string(&recorded_path)
            .map_err(|e| PitlordError::snapshot(format!("read Arcana lexicon.snapshot: {e}")))?;
        if recorded.trim() != arcana_identity {
            return Err(PitlordError::snapshot(
                "stale Arcana snapshot: recorded lexicon.snapshot differs from Arcana CURRENT. Run `arcana sync` before running Pitlord",
            ));
        }
    }
    if !exists(lexicon_root)? {
        return Ok(false);
    }
    require_directory(lexicon_root)?;
    let lexicon_current = lexicon_root.join("CURRENT");
    if !exists(&lexicon_current)? {
        return Ok(false);
    }
    let lexicon_raw = std::fs::read_to_string(&lexicon_current)
        .map_err(|e| PitlordError::snapshot(format!("read Lexicon CURRENT: {e}")))?;
    let lexicon_identity = lexicon_raw.trim();
    if lexicon_identity != arcana_identity {
        return Err(PitlordError::snapshot(format!(
            "stale Arcana snapshot: Arcana CURRENT ({arcana_identity}) does not match Lexicon CURRENT ({lexicon_identity}). Run `arcana sync` before running Pitlord"
        )));
    }

    let snapshots = lexicon_root.join("snapshots");
    if !exists(&snapshots)? {
        return Ok(false);
    }
    require_directory(&snapshots)?;
    let manifest_path = snapshots.join(format!("{digest}.json"));
    if !exists(&manifest_path)? {
        return Ok(false);
    }
    let sources = LexiconSnapshotMetadata::indexed_sources(lexicon_root, lexicon_identity)
        .map_err(|e| {
            PitlordError::snapshot(format!(
                "verify Lexicon snapshot manifest {}: {e}",
                manifest_path.display()
            ))
        })?;
    let root = repo_root
        .canonicalize()
        .map_err(|e| PitlordError::snapshot(format!("open repository: {e}")))?;
    for (path, content_id) in sources {
        verify_source(&root, &path, &content_id)?;
    }
    Ok(true)
}

fn verify_source(root: &Path, path: &str, content_id: &str) -> Result<(), PitlordError> {
    let stale = |reason: &str| {
        PitlordError::snapshot(format!(
            "stale snapshot: indexed file \"{path}\" {reason}. Run `lexicon scan` and `arcana sync` before running Pitlord"
        ))
    };
    let failed = |err: std::io::Error| {
        if err.kind() == std::io::ErrorKind::NotFound {
            stale("was removed")
        } else {
            PitlordError::snapshot(format!("verify indexed file \"{path}\": {err}"))
        }
    };
    let file_path = root.join(path).canonicalize().map_err(failed)?;
    if !file_path.starts_with(root) || !file_path.metadata().map_err(failed)?.is_file() {
        return Err(stale("is not a regular file inside the repository"));
    }
    let mut file = std::fs::File::open(file_path).map_err(failed)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(failed)?;
    if format!("sha256:{:x}", hash.finalize()) != content_id {
        return Err(stale("changed"));
    }
    Ok(())
}

fn require_directory(path: &Path) -> Result<(), PitlordError> {
    let meta = std::fs::metadata(path).map_err(|e| {
        PitlordError::snapshot(format!(
            "open snapshot directory \"{}\": {e}",
            path.display()
        ))
    })?;
    if !meta.is_dir() {
        return Err(PitlordError::snapshot(format!(
            "snapshot path \"{}\" is not a directory",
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

        let resolved = resolve_snapshot(&dir, None).unwrap();
        assert_eq!(resolved, snap);

        let explicit = resolve_snapshot(&dir, Some(&snap)).unwrap();
        assert_eq!(explicit, snap);

        // Graph-only stores cannot prove that live source spans still match.
        let error = verify_current_snapshot(&dir, &snap).unwrap_err();
        assert!(error.to_string().contains("cannot verify indexed sources"));

        std::fs::write(dir.join(".arcana").join("CURRENT"), "bad-id\n").unwrap();
        let err = resolve_snapshot(&dir, None).unwrap_err().to_string();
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

        let resolved = resolve_snapshot(&dir, None).unwrap();
        assert_eq!(resolved, warlock_snap);
        assert_eq!(
            resolve_snapshot(&dir, Some(&legacy_snap)).unwrap(),
            legacy_snap
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lexicon_override_wins_and_inspection_errors_do_not_disable_checks() {
        let dir = std::env::temp_dir().join(format!("pitlord-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let legacy = dir.join(".lexicon");
        let preferred = dir.join(".warlock/lexicon");
        std::fs::create_dir_all(&legacy).unwrap();
        assert_eq!(lexicon_store(&dir, None).unwrap(), legacy);
        std::fs::create_dir_all(&preferred).unwrap();
        assert!(lexicon_store(&dir, None).is_err());
        let custom = dir.join("custom");
        assert_eq!(
            lexicon_store(&dir, Some("custom".as_ref())).unwrap(),
            custom
        );
        assert_eq!(
            lexicon_store(&dir, Some(custom.as_os_str())).unwrap(),
            custom
        );
        std::fs::write(&custom, "not a directory").unwrap();
        assert!(verify_snapshot_freshness(&dir, &custom, "sha256:ab", "ab", &dir).is_err());
        std::fs::write(dir.join("lexicon.snapshot"), "sha256:cd\n").unwrap();
        assert!(verify_snapshot_freshness(&dir, &legacy, "sha256:ab", "ab", &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_stale_arcana_snapshot_when_lexicon_current_differs() {
        let dir = std::env::temp_dir().join(format!(
            "pitlord-snapshot-stale-sync-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let snap = dir
            .join(".warlock")
            .join("arcana")
            .join("snapshots")
            .join("11111111");
        std::fs::create_dir_all(&snap).unwrap();
        std::fs::write(
            dir.join(".warlock").join("arcana").join("CURRENT"),
            "sha256:11111111\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join(".warlock").join("lexicon")).unwrap();
        std::fs::write(
            dir.join(".warlock").join("lexicon").join("CURRENT"),
            "sha256:22222222\n",
        )
        .unwrap();

        let err = resolve_snapshot(&dir, None).unwrap_err().to_string();
        assert!(
            err.contains("stale Arcana snapshot") && err.contains("arcana sync"),
            "unexpected error: {err}"
        );

        // Explicit --snapshot still resolves for intentional historical comparisons.
        assert_eq!(resolve_snapshot(&dir, Some(&snap)).unwrap(), snap);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_stale_snapshot_when_indexed_source_changes_or_disappears() {
        let dir = std::env::temp_dir().join(format!(
            "pitlord-snapshot-stale-source-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let source_path = dir.join("src").join("lib.rs");
        let original = b"pub fn ok() {}\n";
        std::fs::write(&source_path, original).unwrap();
        let original_hash = format!("sha256:{:x}", Sha256::digest(original));

        let manifest = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "state_commit": "abc",
            "languages": [{
                "language": "rust", "adapter_version": "1", "repository": "repo",
                "schema_version": 1, "analysis_config_id": original_hash,
                "files": [{
                    "language": "rust", "path": "src/lib.rs",
                    "content_id": original_hash, "object_id": original_hash,
                }]
            }]
        }))
        .unwrap();
        let digest = format!(
            "{:x}",
            Sha256::new()
                .chain_update(b"lexicon:snapshot:v1\0")
                .chain_update(&manifest)
                .finalize()
        );
        let snap = dir
            .join(".warlock")
            .join("arcana")
            .join("snapshots")
            .join(&digest);
        std::fs::create_dir_all(&snap).unwrap();
        std::fs::write(
            dir.join(".warlock").join("arcana").join("CURRENT"),
            format!("sha256:{digest}\n"),
        )
        .unwrap();
        std::fs::write(snap.join("lexicon.snapshot"), format!("sha256:{digest}\n")).unwrap();

        let lex_snaps = dir.join(".warlock").join("lexicon").join("snapshots");
        std::fs::create_dir_all(&lex_snaps).unwrap();
        std::fs::write(
            dir.join(".warlock").join("lexicon").join("CURRENT"),
            format!("sha256:{digest}\n"),
        )
        .unwrap();
        let manifest_path = lex_snaps.join(format!("{digest}.json"));
        std::fs::write(&manifest_path, b"{}").unwrap();
        assert!(
            resolve_snapshot(&dir, None)
                .unwrap_err()
                .to_string()
                .contains("verify Lexicon snapshot manifest")
        );
        std::fs::write(manifest_path, manifest).unwrap();

        // Matching snapshot + unchanged source passes.
        assert_eq!(resolve_snapshot(&dir, None).unwrap(), snap);

        let store = dir.join("other-arcana");
        let custom = store.join("snapshots").join(&digest);
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(store.join("CURRENT"), format!("sha256:{digest}\n")).unwrap();
        assert_eq!(verify_current_snapshot(&dir, &custom).unwrap(), custom);
        assert!(verify_current_snapshot(&dir, &store.join("snapshots/older")).is_err());

        // Modified source fails closed.
        std::fs::write(&source_path, b"pub fn changed() {}\n").unwrap();
        let err = resolve_snapshot(&dir, None).unwrap_err().to_string();
        assert!(
            err.contains("stale snapshot") && err.contains("src/lib.rs"),
            "unexpected error: {err}"
        );

        let custom_err = verify_current_snapshot(&dir, &custom)
            .unwrap_err()
            .to_string();
        assert!(custom_err.contains("stale snapshot") && custom_err.contains("src/lib.rs"));
        assert_eq!(resolve_snapshot(&dir, Some(&custom)).unwrap(), custom);

        // Removed source fails closed.
        std::fs::remove_file(&source_path).unwrap();
        let err = resolve_snapshot(&dir, None).unwrap_err().to_string();
        assert!(
            err.contains("stale snapshot") && err.contains("removed"),
            "unexpected error: {err}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
