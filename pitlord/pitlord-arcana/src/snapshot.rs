use std::path::{Path, PathBuf};

use pitlord_core::PitlordError;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct LexiconSnapshotManifest {
    #[serde(default)]
    languages: Option<Vec<LexiconLanguageEntry>>,
}

#[derive(Deserialize)]
struct LexiconLanguageEntry {
    #[serde(default)]
    files: Option<Vec<LexiconFileEntry>>,
}

#[derive(Deserialize)]
struct LexiconFileEntry {
    path: String,
    content_id: String,
}

/// Resolves an Arcana snapshot directory from an explicit snapshot path,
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
    // Keep the policy input tied to --repo even when the shell configures another Arcana store.
    let state_root = default_arcana_state_root(repo_root);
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
    verify_snapshot_freshness(repo_root, identity, digest, &snapshot_dir)?;
    Ok(snapshot_dir)
}

fn verify_snapshot_freshness(
    repo_root: &Path,
    arcana_identity: &str,
    digest: &str,
    snapshot_dir: &Path,
) -> Result<(), PitlordError> {
    let Some(lexicon_root) = existing_lexicon_state_root(repo_root) else {
        return Ok(());
    };
    let lexicon_current = lexicon_root.join("CURRENT");
    if !lexicon_current.exists() {
        return Ok(());
    }
    let lexicon_raw = std::fs::read_to_string(&lexicon_current)
        .map_err(|e| PitlordError::snapshot(format!("read Lexicon CURRENT: {e}")))?;
    let lexicon_identity = lexicon_raw.trim();
    if lexicon_identity != arcana_identity {
        return Err(PitlordError::snapshot(format!(
            "stale Arcana snapshot: Arcana CURRENT ({arcana_identity}) does not match Lexicon CURRENT ({lexicon_identity}); run `arcana sync` before running Pitlord (or pass --snapshot explicitly)"
        )));
    }

    let recorded_path = snapshot_dir.join("lexicon.snapshot");
    if recorded_path.exists() {
        let recorded_raw = std::fs::read_to_string(&recorded_path)
            .map_err(|e| PitlordError::snapshot(format!("read Arcana lexicon.snapshot: {e}")))?;
        let recorded = recorded_raw.trim();
        if recorded != lexicon_identity {
            return Err(PitlordError::snapshot(format!(
                "stale Arcana snapshot: recorded lexicon.snapshot ({recorded}) does not match Lexicon CURRENT ({lexicon_identity}); run `arcana sync` before running Pitlord"
            )));
        }
    }

    let manifest_path = lexicon_root
        .join("snapshots")
        .join(format!("{digest}.json"));
    if !manifest_path.exists() {
        return Ok(());
    }
    let manifest_bytes = std::fs::read(&manifest_path).map_err(|e| {
        PitlordError::snapshot(format!(
            "read Lexicon snapshot manifest \"{}\": {e}",
            manifest_path.display()
        ))
    })?;
    let manifest: LexiconSnapshotManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|e| {
            PitlordError::snapshot(format!(
                "parse Lexicon snapshot manifest \"{}\": {e}",
                manifest_path.display()
            ))
        })?;
    for language in manifest.languages.into_iter().flatten() {
        for file in language.files.into_iter().flatten() {
            if !file.content_id.starts_with("sha256:") || file.path.is_empty() {
                continue;
            }
            let disk_path = repo_root.join(&file.path);
            let bytes = match std::fs::read(&disk_path) {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    return Err(PitlordError::snapshot(format!(
                        "stale snapshot: indexed file \"{}\" was removed since {arcana_identity}; run `lexicon scan` and `arcana sync` before running Pitlord",
                        file.path
                    )));
                }
                Err(err) => {
                    return Err(PitlordError::snapshot(format!(
                        "verify indexed file \"{}\": {err}",
                        file.path
                    )));
                }
            };
            let actual = format!("sha256:{:x}", Sha256::digest(&bytes));
            if actual != file.content_id {
                return Err(PitlordError::snapshot(format!(
                    "stale snapshot: indexed file \"{}\" changed since {arcana_identity}; run `lexicon scan` and `arcana sync` before running Pitlord",
                    file.path
                )));
            }
        }
    }
    Ok(())
}

fn existing_lexicon_state_root(repo_root: &Path) -> Option<PathBuf> {
    let warlock = repo_root.join(".warlock").join("lexicon");
    if warlock.exists() {
        return Some(warlock);
    }
    let legacy = repo_root.join(".lexicon");
    if legacy.exists() {
        return Some(legacy);
    }
    None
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

        let resolved = resolve_snapshot(&dir, None).unwrap();
        assert_eq!(resolved, snap);

        let explicit = resolve_snapshot(&dir, Some(&snap)).unwrap();
        assert_eq!(explicit, snap);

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

        let digest = "33333333";
        let snap = dir
            .join(".warlock")
            .join("arcana")
            .join("snapshots")
            .join(digest);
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
        let manifest = serde_json::json!({
            "version": 1,
            "state_commit": "abc",
            "languages": [{
                "files": [{
                    "path": "src/lib.rs",
                    "content_id": original_hash,
                }]
            }]
        });
        std::fs::write(
            lex_snaps.join(format!("{digest}.json")),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();

        // Matching snapshot + unchanged source passes.
        assert_eq!(resolve_snapshot(&dir, None).unwrap(), snap);

        // Modified source fails closed.
        std::fs::write(&source_path, b"pub fn changed() {}\n").unwrap();
        let err = resolve_snapshot(&dir, None).unwrap_err().to_string();
        assert!(
            err.contains("stale snapshot") && err.contains("src/lib.rs"),
            "unexpected error: {err}"
        );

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
