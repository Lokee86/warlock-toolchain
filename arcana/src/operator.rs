//! Native entry points shared by the Arcana CLI and linked operator hosts.

pub use crate::cli::{
    CliParseError, Command, GraphSelection, ImpactCommand, ImportFactsCommand, ProtocolCommand,
    QueryCommand, SemanticQueryCommand, SnapshotQueryCommand, StatusCommand, USAGE,
    UpdateFactsCommand, VectorizeCommand, parse,
};
pub use crate::cli_commands::{CliCommandError, run_import_facts};
pub use crate::cli_impact::run_impact;
pub use crate::cli_protocol::run_protocol;
pub use crate::cli_query::{run_query, run_snapshot_query};
pub use crate::cli_status::{ArcanaStatus, run_status};
pub use crate::cli_update::run_update_facts;
pub use crate::cli_vectors::{
    run_semantic_query, run_semantic_query_pinned, run_vectorize, run_vectorize_pinned,
};
