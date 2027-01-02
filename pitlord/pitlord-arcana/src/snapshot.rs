use std::ops::Deref;
use std::path::{Path, PathBuf};

use arcana::managed::config::selected_state_root;
use arcana::publication::{Pin, pin_graph_path, pin_repository};
use pitlord_core::PitlordError;
use sha2::{Digest, Sha256};

/// Keep the selected index and graph alive until the entire Pitlord operation
/// completes, including source checks and both sides of a comparison.
#[derive(Debug, Default)]
pub struct ResolvedSnapshot {
    path: PathBuf,
    _pin: Option<Pin>,
}

impl Deref for ResolvedSnapshot {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

fn snapshot_error(e: std::io::Error) -> PitlordError {
    PitlordError::snapshot(format!("open Arcana publication: {e}"))
}

/// An explicit snapshot is a historical graph or a standalone import. No
/// current-source assumption is valid for such a comparison.
pub fn resolve_snapshot(
    repo: &Path,
    explicit: Option<&Path>,
) -> Result<ResolvedSnapshot, PitlordError> {
    if let Some(path) = explicit.filter(|path| !path.as_os_str().is_empty()) {
        require_directory(path)?;
        let pin = pin_graph_path(path).map_err(snapshot_error)?;
        return Ok(ResolvedSnapshot {
            path: path.to_path_buf(),
            _pin: pin,
        });
    }
    let state = selected_state_root(repo, None).map_err(PitlordError::snapshot)?;
    resolve_current(repo, &state, None)
}

/// Hosts pin a graph across tools. An automatically selected pin is still live.
pub fn resolve_for_evaluation(
    repo: &Path,
    explicit: Option<&Path>,
    verify_current: bool,
    needs_graph: bool,
) -> Result<ResolvedSnapshot, PitlordError> {
    if verify_current {
        let path = explicit
            .ok_or_else(|| PitlordError::invalid("--verify-current requires --snapshot"))?;
        return verify_current_snapshot(repo, path);
    }
    if needs_graph {
        resolve_snapshot(repo, explicit)
    } else {
        Ok(ResolvedSnapshot::default())
    }
}

/// A live check of an explicitly selected graph must still refer to the
/// current generation of its own store, even if a compaction retained S.
pub fn verify_current_snapshot(
    repo: &Path,
    snapshot: &Path,
) -> Result<ResolvedSnapshot, PitlordError> {
    let requested = pin_graph_path(snapshot)
        .map_err(snapshot_error)?
        .ok_or_else(|| PitlordError::invalid("--verify-current requires a managed Arcana graph"))?;
    resolve_current(repo, requested.root(), Some(&requested.generation))
}

fn resolve_current(
    repo: &Path,
    state: &Path,
    expected: Option<&str>,
) -> Result<ResolvedSnapshot, PitlordError> {
    let pin = pin_repository(repo, state, None).map_err(snapshot_error)?;
    if expected.is_some_and(|id| id != pin.generation) {
        return Err(PitlordError::snapshot(
            "stale snapshot: the selected Arcana generation changed. Refresh the graph.",
        ));
    }
    let sources = pin
        .source_digests()
        .map_err(|e| PitlordError::snapshot(format!("verify Arcana index manifest: {e}")))?;
    let root = repo
        .canonicalize()
        .map_err(|e| PitlordError::snapshot(format!("open repository: {e}")))?;
    for (path, content_id) in sources {
        verify_source(&root, &path, &content_id)?;
    }
    // Digests alone cannot detect new files or changed analysis settings.
    let status = arcana::managed::api::status_for_pin(repo, state, &pin)
        .map_err(|e| PitlordError::snapshot(format!("verify Arcana source inventory: {e}")))?;
    if status.stale {
        return Err(PitlordError::snapshot(
            "stale snapshot: source inventory or configuration changed. Run `arcana scan`.",
        ));
    }
    Ok(ResolvedSnapshot {
        path: pin.graph.clone(),
        _pin: Some(pin),
    })
}
fn verify_source(root: &Path, path: &str, content_id: &str) -> Result<(), PitlordError> {
    let stale = |reason: &str| {
        PitlordError::snapshot(format!(
            "stale snapshot: indexed file \"{path}\" {reason}. Run `arcana scan` before running Pitlord"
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
    use arcana::{AdapterHost, Arcana};
    use std::fs;

    #[test]
    fn uninitialized_and_legacy_heads_are_not_managed_graphs() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        let legacy = repo.join(".warlock/arcana");
        let old = legacy.join("snapshots/abcd");
        fs::create_dir_all(&old).unwrap();
        fs::write(legacy.join("CURRENT"), "sha256:abcd\n").unwrap();
        let state = selected_state_root(repo, Some(&legacy)).unwrap();
        assert!(resolve_current(repo, &state, None).is_err());
        assert!(verify_current_snapshot(repo, &old).is_err());
        assert_eq!(
            fs::read_to_string(legacy.join("CURRENT")).unwrap(),
            "sha256:abcd\n"
        );
        let standalone = repo.join("import");
        fs::create_dir(&standalone).unwrap();
        let resolved = resolve_snapshot(repo, Some(&standalone)).unwrap();
        assert_eq!(&*resolved, standalone);
        assert!(resolved._pin.is_none());
    }

    #[test]
    fn current_graph_requires_matching_generation_and_unchanged_sources() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        let adapters = temp.path().join("adapters");
        let state = temp.path().join("custom/v2");
        fs::create_dir(&repo).unwrap();
        fs::create_dir_all(adapters.join("python")).unwrap();
        let source = repo.join("mod.py");
        fs::write(&source, "def ready():\n    return True\n").unwrap();
        let host = AdapterHost::new(&adapters);
        let (arcana, _) =
            Arcana::initialize_at(&repo, &state, host, Some(&["python".into()])).unwrap();
        let selected = resolve_current(&repo, &state, None).unwrap();
        assert!(selected.join("repository.manifest").is_file());
        verify_current_snapshot(&repo, &selected).unwrap();
        use pitlord_core::{GraphSource, LoadOptions};
        let graph = crate::RepositoryGraphSource
            .load_graph_with_options(
                &selected,
                &LoadOptions {
                    source_prefixes: vec![".".into()],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(graph.source_languages["mod.py"], "python");
        assert!(verify_current_snapshot(temp.path(), &selected).is_err());

        arcana::managed::config::update_enabled_languages_at(&repo, &state, &["rust".into()])
            .unwrap();
        assert!(resolve_current(&repo, &state, None).is_err());
        assert!(resolve_snapshot(&repo, Some(&selected)).is_ok());
        arcana::managed::config::update_enabled_languages_at(&repo, &state, &["python".into()])
            .unwrap();
        resolve_current(&repo, &state, None).unwrap();

        let added = repo.join("new.py");
        fs::write(&added, "def added(): pass\n").unwrap();
        let stale = resolve_current(&repo, &state, None)
            .unwrap_err()
            .to_string();
        assert!(stale.contains("source inventory"), "{stale}");
        assert!(resolve_snapshot(&repo, Some(&selected)).is_ok());
        fs::remove_file(added).unwrap();

        fs::write(&source, "def renamed():\n    return False\n").unwrap();
        let stale = verify_current_snapshot(&repo, &selected)
            .unwrap_err()
            .to_string();
        assert!(
            stale.contains("mod.py") && stale.contains("changed"),
            "{stale}"
        );
        arcana.scan().unwrap();
        let current = resolve_current(&repo, &state, None).unwrap();
        assert_ne!(&*selected, &*current);
        assert!(verify_current_snapshot(&repo, &selected).is_err());
        let historical = resolve_snapshot(&repo, Some(&selected)).unwrap();
        assert!(historical._pin.is_some());

        fs::remove_file(&source).unwrap();
        let removed = resolve_current(&repo, &state, None)
            .unwrap_err()
            .to_string();
        assert!(
            removed.contains("mod.py") && removed.contains("removed"),
            "{removed}"
        );
    }
}
