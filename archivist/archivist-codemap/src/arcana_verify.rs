use std::path::Path;

use arcana::repository::RepositoryQuerySnapshot;
use archivist_core::diagnostics::{ArchivistError, Diagnostic};

use crate::codemap::{CodeTarget, CodemapEntry};

fn open_graph(
    directory: &Path,
) -> Result<(Option<arcana::publication::Pin>, RepositoryQuerySnapshot), ArchivistError> {
    let pin = arcana::publication::pin_graph_path(directory)
        .map_err(|err| ArchivistError::InvalidConfig(format!("pin Arcana graph: {err}")))?;
    let path = pin.as_ref().map_or(directory, |pin| pin.graph.as_path());
    let query = RepositoryQuerySnapshot::open(path.join("repository.manifest"))
        .map_err(|err| ArchivistError::InvalidConfig(format!("open Arcana snapshot: {err}")))?;
    Ok((pin, query))
}

/// Verifies authored codemap entries directly in-process against a compiled
/// Arcana snapshot directory (no subprocess spawning).
pub fn verify_against_arcana(
    arcana_snapshot_dir: &Path,
    entries: &[CodemapEntry],
) -> Result<Vec<Diagnostic>, ArchivistError> {
    let (_pin, query) = open_graph(arcana_snapshot_dir)?;

    let lookup_error = |err| ArchivistError::InvalidConfig(format!("query Arcana snapshot: {err}"));
    let mut diagnostics = Vec::new();
    for entry in entries {
        let found = match &entry.target {
            CodeTarget::File { path } => !query
                .node_ids_by_path(path)
                .map_err(lookup_error)?
                .is_empty(),
            CodeTarget::Folder { path } => {
                // Prefix queries include exact matches. A folder must contain a descendant.
                let descendants = query.node_ids_by_path_prefix(path).map_err(lookup_error)?;
                descendants.len() > query.node_ids_by_path(path).map_err(lookup_error)?.len()
            }
            CodeTarget::Symbol { path, symbol } => {
                let by_name = query.node_ids_by_name(symbol).map_err(lookup_error)?;
                if let Some(expected_path) = path {
                    let by_path = query
                        .node_ids_by_path(expected_path)
                        .map_err(lookup_error)?;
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
                    format!(
                        "authored codemap target {:?} not found in Arcana snapshot",
                        entry.target
                    ),
                )
                .with_location(&entry.doc_path, Some(entry.line)),
            );
        }
    }
    Ok(diagnostics)
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CodemapCandidate {
    pub target: CodeTarget,
    pub score: f64,
    pub matched_terms: Vec<String>,
}

/// Recommends candidate code targets from an Arcana snapshot by matching
/// distinctive identifier tokens from `doc_text` against `RepositoryQuerySnapshot`.
pub fn recommend_codemap_targets(
    arcana_snapshot_dir: &Path,
    doc_text: &str,
    max_results: usize,
) -> Result<Vec<CodemapCandidate>, ArchivistError> {
    if max_results == 0 {
        return Ok(Vec::new());
    }
    let (_pin, query) = open_graph(arcana_snapshot_dir)?;

    let mut terms: Vec<String> = doc_text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|tok| tok.len() >= 4 && tok.contains('_'))
        .map(str::to_owned)
        .collect();
    terms.sort();
    terms.dedup();

    let mut scored: std::collections::BTreeMap<CodeTarget, (f64, Vec<String>)> =
        std::collections::BTreeMap::new();
    for term in terms {
        let (count, matches) = query.search_matches(&term, 8).map_err(|err| {
            ArchivistError::InvalidConfig(format!("search Arcana snapshot: {err}"))
        })?;
        if count > 0 {
            for (_rank, _fields, node) in matches {
                let target = if node.fact.name == node.fact.path
                    || node.fact.path.ends_with(&node.fact.name)
                {
                    CodeTarget::File {
                        path: node.fact.path.clone(),
                    }
                } else {
                    CodeTarget::Symbol {
                        path: Some(node.fact.path.clone()),
                        symbol: node.fact.name.clone(),
                    }
                };
                let weight = if node.fact.name == term { 2.0 } else { 1.0 };
                let entry = scored.entry(target).or_insert_with(|| (0.0, Vec::new()));
                entry.0 += weight;
                if !entry.1.contains(&term) {
                    entry.1.push(term.clone());
                }
            }
        }
    }

    let mut results: Vec<CodemapCandidate> = scored
        .into_iter()
        .map(|(target, (score, matched_terms))| CodemapCandidate {
            target,
            score,
            matched_terms,
        })
        .collect();
    results.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.target.cmp(&b.target))
    });
    results.truncate(max_results);
    Ok(results)
}
