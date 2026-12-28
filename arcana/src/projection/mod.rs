//! Join a verified index with the graph projector. Never select a repository head.
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use arcana_graph::projection::ProjectionError;
use arcana_index::reader::SnapshotMetadata;

use crate::cli_compile::{REPOSITORY_STORE_FILE, publish_incremental_graph_with_identity};
use crate::cli_compile_compact::write_compiled_compact_owned;
use crate::cli_update::write_graph_update;
use crate::publication::Head;
use crate::repository::{
    IncrementalError, RepositoryCompileError, RepositoryUpdateBase,
    plan_compact_delta_edge_changes_from_store, repository_artifact_file_checksum,
};
use crate::repository_store::{RepositoryStoreWriteError, rewrite_repository_store};

mod input;
mod origins;
use crate::publication::locations::Locations;
use origins::Metadata;

pub(super) struct Projection {
    pub mode: &'static str,
    pub fallback: Option<&'static str>,
    pub warnings: Vec<String>,
    pub languages: BTreeMap<String, String>,
    pub locations: Locations,
}

/// The generation is self-contained, including its packed base graph, so
/// reclamation never needs to follow a chain of directories.
pub(super) fn build(
    input: &SnapshotMetadata,
    output: &Path,
    base: Option<(&Head, &SnapshotMetadata)>,
) -> io::Result<Projection> {
    let fallback = match base {
        None => None,
        Some((head, _)) if !head.warnings.is_empty() => Some("previous-compatibility-warnings"),
        Some((_, previous)) if input.shared_objects_changed(previous) => {
            Some("shared-objects-changed")
        }
        Some((head, previous)) => {
            let changes = input.changed_paths(previous);
            let mut paths = changes.changed;
            paths.extend(changes.added);
            paths.extend(changes.removed);
            paths.sort_unstable();
            paths.dedup();
            if paths.is_empty() {
                Some("no-changed-paths")
            } else {
                let mut metadata = Metadata {
                    languages: overlay_languages(input, head, &paths)?,
                    ..Default::default()
                };
                match incremental(input, output, (head, previous), &paths, &mut metadata)? {
                    Ok((warnings, locations)) => {
                        return Ok(Projection {
                            mode: "overlay",
                            fallback: None,
                            warnings,
                            languages: metadata.languages,
                            locations,
                        });
                    }
                    Err(reason) => Some(reason),
                }
            }
        }
    };
    let mut metadata = Metadata {
        languages: input.source_languages(),
        ..Default::default()
    };
    let (repository, warnings) = input::full(input, &mut metadata)?;
    write_compiled_compact_owned(output, repository, "arcana-index", input.id())
        .map_err(io::Error::other)?;
    Ok(Projection {
        mode: "rebuild",
        fallback,
        warnings,
        languages: metadata.languages,
        locations: metadata.origins.finish(input)?,
    })
}

fn overlay_languages(
    input: &SnapshotMetadata,
    head: &Head,
    changed: &[String],
) -> io::Result<BTreeMap<String, String>> {
    let mut languages = input.source_languages();
    for (path, label) in head.source_languages()? {
        if changed.binary_search(&path).is_err()
            && let Some(previous) = languages.get_mut(&path)
        {
            *previous = label;
        }
    }
    Ok(languages)
}

// Only known, unsupported deltas select a clean build. All corruption, write
// failures and other errors propagate, even if a rebuild might conceal them.
fn incremental(
    input: &SnapshotMetadata,
    output: &Path,
    (previous, prior): (&Head, &SnapshotMetadata),
    changed: &[String],
    metadata: &mut Metadata,
) -> io::Result<Result<(Vec<String>, Locations), &'static str>> {
    let base = RepositoryUpdateBase::open(previous.graph.join("repository.manifest"))
        .map_err(io::Error::other)?;
    let mut store = base.open_incremental_store().map_err(io::Error::other)?;
    input
        .verify_unchanged(&changed.iter().cloned().collect())
        .map_err(io::Error::other)?;
    let (delta, warnings) = match input::delta(input, changed, &mut store, metadata) {
        Ok(delta) => delta,
        Err(input::InputError::Graph(ProjectionError::UnknownRelationshipNode)) => {
            return Ok(Err("dangling-edge-endpoint"));
        }
        Err(error) => return Err(error.into()),
    };
    let edges = match plan_compact_delta_edge_changes_from_store(&mut store, &delta, changed) {
        Ok(edges) => edges,
        Err(IncrementalError::NodeSetChanged { .. }) => return Ok(Err("changed-node-set")),
        Err(IncrementalError::Compile(
            RepositoryCompileError::MissingEdgeEndpoint { .. }
            | RepositoryCompileError::MissingUnresolvedSource { .. },
        )) => return Ok(Err("dangling-edge-endpoint")),
        Err(e) => return Err(io::Error::other(e)),
    };
    let path = output.join(REPOSITORY_STORE_FILE);
    let rewrite = match rewrite_repository_store(&path, &mut store, changed, &delta) {
        Ok(rewrite) => rewrite,
        Err(RepositoryStoreWriteError::ReplacementNodeSetMismatch) => {
            return Ok(Err("changed-node-set"));
        }
        Err(error) => return Err(io::Error::other(error)),
    };
    let checksum = repository_artifact_file_checksum(&path).map_err(io::Error::other)?;
    let repository_id = rewrite.repository_identity(checksum);
    let composed = base.overlay_changes().compose(&edges);
    write_graph_update(output, &base.base_graph_path(), &composed, changed.len())
        .map_err(io::Error::other)?;
    publish_incremental_graph_with_identity(
        output,
        repository_id,
        checksum,
        "arcana-index",
        input.id(),
        rewrite.write,
    )
    .map_err(io::Error::other)?;
    let locations = std::mem::take(&mut metadata.origins)
        .overlay(previous, input, prior, changed, &mut store)?;
    Ok(Ok((warnings, locations)))
}

#[cfg(test)]
mod tests;
