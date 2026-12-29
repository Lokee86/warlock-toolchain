//! Language adapters and normalized semantic facts for explicit source inputs.

pub mod adapters;
mod analysis;
pub mod facts;
#[doc(hidden)]
pub mod fast_hash;
pub mod identity;
pub mod ignore;
pub mod inspect;
pub mod languages;
#[doc(hidden)]
pub mod perf;

pub use adapters::{
    ADAPTER_CONTRACT_VERSION, AdapterContract, AdapterError, AdapterHost, AdapterMode,
    AdapterRequest, CapabilityLevel, LanguageAdapter, VerificationCapabilities,
    verification_capabilities,
};
pub use analysis::{Analysis, normalize_owner_cow};
pub use facts::{
    DeclarationFacts, EdgeRecord, FACT_SCHEMA_VERSION, FactHeader, FactRecord, FactStream,
    NodeRecord, ParameterFact, SourceSpan, UnresolvedRecord, ValidationError,
};
pub use identity::{InvalidSha256Id, content_id, node_id, validate_sha256_id};
pub use ignore::{IGNORE_FILE_NAME, IgnorePolicy, ignored_directory};
pub use inspect::{
    ARTIFACT_INSPECT_SCHEMA, ArtifactFile, ArtifactInspectReport, ArtifactInspectRequest,
};

pub const PROJECT_NAME: &str = "Lexicon";
pub const PROJECT_VERSION: &str = env!("CARGO_PKG_VERSION");
