//! Optional semantic indexing over deterministic Arcana graph facts.

use std::path::Path;

/// The facade retains the lease for this exact graph throughout the operation.
/// Never discover a repository head inside the graph crate.
#[derive(Clone, Copy)]
pub struct VectorTarget<'a> {
    state: &'a Path,
    graph: &'a Path,
    digest: &'a str,
}

impl<'a> VectorTarget<'a> {
    pub fn new(
        state: &'a Path,
        graph: &'a Path,
        generation: &'a str,
    ) -> Result<Self, VectorIndexError> {
        let digest = generation
            .strip_prefix("sha256:")
            .filter(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
            .ok_or_else(|| {
                VectorIndexError::InvalidState("invalid generation identifier".into())
            })?;
        Ok(Self {
            state,
            graph,
            digest,
        })
    }
}

mod build;
mod cache;
mod client;
mod documents;
mod error;
mod http;
mod index;
mod search;

pub use build::{
    BuildOptions, BuildSummary, build_current_index, build_current_index_with_options,
};
pub use client::{
    DEFAULT_DIMENSIONS, DEFAULT_ENDPOINT, DEFAULT_IDENTITY, DEFAULT_MODEL, Embedder,
    EmbeddingClient,
};
pub use documents::{
    GraphDocument, SEMANTIC_ELIGIBILITY_POLICY_VERSION, graph_documents, semantic_eligible,
};
pub use error::EmbeddingError;
pub use http::HttpError;
pub use index::{IndexManifest, SearchHit, VectorIndexError, current_index_directory};
pub use search::{search_current_index, search_expected_index};

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
