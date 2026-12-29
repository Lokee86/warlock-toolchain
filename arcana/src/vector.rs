//! Optional vectors use the same physical generation and lease as graph queries.
use std::path::{Path, PathBuf};

use crate::publication;
use arcana_graph::vector as graph;
use arcana_index::config::reject_symlink_path;

pub use graph::{
    BuildOptions, BuildSummary, DEFAULT_DIMENSIONS, DEFAULT_ENDPOINT, DEFAULT_IDENTITY,
    DEFAULT_MODEL, Embedder, EmbeddingClient, EmbeddingError, GraphDocument, HttpError,
    IndexManifest, SEMANTIC_ELIGIBILITY_POLICY_VERSION, SearchHit, VectorIndexError,
    graph_documents, semantic_eligible,
};

fn selected<T>(
    state: &Path,
    identity: &str,
    action: impl FnOnce(graph::VectorTarget<'_>) -> Result<T, VectorIndexError>,
) -> Result<T, VectorIndexError> {
    let pin = publication::pin(state, None)?;
    action(target(&pin, identity)?)
}

pub(crate) fn target<'a>(
    pin: &'a publication::Pin,
    identity: &str,
) -> Result<graph::VectorTarget<'a>, VectorIndexError> {
    let state = pin.root();
    let target = graph::VectorTarget::new(state, &pin.graph, &pin.generation)?;
    let directory = graph::current_index_directory(target, identity)?;
    reject_symlink_path(&directory)?;
    reject_symlink_path(&state.join("vector-cache").join(identity))?;
    Ok(target)
}

pub fn current_index_directory(
    state: impl AsRef<Path>,
    identity: &str,
) -> Result<PathBuf, VectorIndexError> {
    selected(state.as_ref(), identity, |target| {
        graph::current_index_directory(target, identity)
    })
}

pub fn build_current_index(
    state: impl AsRef<Path>,
    embedder: &dyn Embedder,
    batch_size: usize,
) -> Result<BuildSummary, VectorIndexError> {
    selected(state.as_ref(), embedder.identity(), |target| {
        graph::build_current_index(target, embedder, batch_size)
    })
}

pub fn build_current_index_with_options(
    state: impl AsRef<Path>,
    embedder: &dyn Embedder,
    options: BuildOptions,
) -> Result<BuildSummary, VectorIndexError> {
    selected(state.as_ref(), embedder.identity(), |target| {
        graph::build_current_index_with_options(target, embedder, options)
    })
}

pub fn search_current_index(
    state: impl AsRef<Path>,
    embedder: &dyn Embedder,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchHit>, VectorIndexError> {
    selected(state.as_ref(), embedder.identity(), |target| {
        graph::search_current_index(target, embedder, query, limit)
    })
}

pub fn search_expected_index(
    state: impl AsRef<Path>,
    generation: &str,
    embedder: &dyn Embedder,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchHit>, VectorIndexError> {
    selected(state.as_ref(), embedder.identity(), |target| {
        graph::search_expected_index(target, generation, embedder, query, limit)
    })
}
