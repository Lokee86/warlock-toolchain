//! Arcana owns a single repository publication for an index and its graph.

pub mod commands;
pub mod managed;
pub mod publication;

pub use arcana_graph::{
    Edge, EdgeKind, GraphDataset, NodeId, benchmark, protocol, repository, repository_store,
    snapshot, storage, synthetic, traversal,
};
pub use arcana_index as index;
pub use managed::*;

mod cli;
mod cli_commands;
mod cli_compile;
mod cli_compile_compact;
mod cli_impact;
mod cli_protocol;
mod cli_query;
mod cli_status;
mod cli_update;
mod cli_vectors;

#[cfg(test)]
mod cli_status_tests;
#[cfg(test)]
mod cli_tests;
#[cfg(test)]
mod cli_update_tests;

pub mod operator;
mod projection;
pub mod vector;

/// Product name presented by the Arcana library and CLI.
pub const PROJECT_NAME: &str = "Arcana";

/// Package version supplied by the release workflow or, for standalone Cargo
/// builds, by the package manifest.
pub const PROJECT_VERSION: &str = match option_env!("ARCANA_RELEASE_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Returns the short project description used by integrations.
pub const fn about() -> &'static str {
    "repository index and graph"
}

#[cfg(test)]
mod tests {
    use super::{PROJECT_NAME, PROJECT_VERSION, about};

    #[test]
    fn exposes_stable_project_metadata() {
        assert_eq!(PROJECT_NAME, "Arcana");
        assert!(!PROJECT_VERSION.is_empty());
        assert_eq!(about(), "repository index and graph");
    }
}
