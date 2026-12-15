use std::path::Path;

use arcana::repository::{RepositoryQuerySnapshot, normalize_repository_path};
use archivist_core::diagnostics::{ArchivistError, Diagnostic};

use crate::codemap::{CodeTarget, CodemapEntry};

/// Verifies authored codemap entries directly in-process against a compiled
/// Arcana snapshot directory (no subprocess spawning).
pub fn verify_against_arcana(
    arcana_snapshot_dir: &Path,
    entries: &[CodemapEntry],
) -> Result<Vec<Diagnostic>, ArchivistError> {
    let manifest_path = arcana_snapshot_dir.join("repository.manifest");
    let query = RepositoryQuerySnapshot::open(&manifest_path)
        .map_err(|err| ArchivistError::InvalidConfig(format!("open Arcana snapshot: {err}")))?;

    let mut diagnostics = Vec::new();
    for entry in entries {
        let found = match &entry.target {
            CodeTarget::File { path } => {
                let norm = normalize_repository_path(path).unwrap_or_else(|_| path.clone());
                query
                    .node_ids_by_path(&norm)
                    .map(|ids| !ids.is_empty())
                    .unwrap_or(false)
            }
            CodeTarget::Folder { path } => {
                let prefix = normalize_repository_path(path).unwrap_or_else(|_| path.clone());
                query
                    .search_matches(&prefix, 1)
                    .map(|(count, _)| count > 0)
                    .unwrap_or(false)
            }
            CodeTarget::Symbol { path, symbol } => {
                let by_name = query.node_ids_by_name(symbol).unwrap_or_default();
                if let Some(expected_path) = path {
                    let norm = normalize_repository_path(expected_path)
                        .unwrap_or_else(|_| expected_path.clone());
                    let by_path = query.node_ids_by_path(&norm).unwrap_or_default();
                    by_name.iter().any(|id| by_path.binary_search(id).is_ok())
                } else {
                    !by_name.is_empty()
                }
            }
        };
        if !found {
            diagnostics.push(
                Diagnostic::error(
                    "CODEMAP_MISSING_TARGET",
                    format!("authored codemap target {:?} not found in Arcana snapshot", entry.target),
                )
                .with_location(&entry.doc_path, Some(entry.line)),
            );
        }
    }
    Ok(diagnostics)
}
