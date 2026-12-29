//! Single-writer coordination for the semantic index and repository graph.

pub mod api;
pub mod config;
pub mod consumer;
mod gc;
mod lock;
mod report;
mod scan;
mod store;
pub mod watch;

pub use api::{Arcana, ArcanaError, DoctorCheck, DoctorReport, StatusReport, doctor, status};
pub use config::{
    Config, config_path, find_adapter_root, find_adapter_root_from, load_config,
    normalize_enabled_languages, save_config, save_config_with_languages, state_root,
    update_enabled_languages,
};
pub use consumer::{
    CONSUMER_STATE_VERSION, CONSUMER_VERSION, ConsumerDefinition, ConsumerSuccessState,
    DEFAULT_CONSUMER_TIMEOUT, add_consumer_definition, list_consumer_paths,
    load_consumer_definition, remove_consumer_definition, run_consumer, run_consumers, timeout_for,
    validate_consumer_name,
};
pub use gc::{GcPlan, GcResult};
pub use lock::StoreLock;
pub use report::{ScanOutcome, ScanReport};
pub use scan::ScanEngine;
pub use store::{PinnedIndex, Store};
pub use watch::{WatchNotice, WatchOptions, WatchSource, WatchStop};

pub use arcana_index::lexicon::{
    AdapterHost, ArtifactInspectReport, ArtifactInspectRequest, IGNORE_FILE_NAME, IgnorePolicy,
    adapters, inspect, languages, validate_sha256_id,
};
pub use arcana_index::{
    ANALYSIS_CONFIG_ID, CONFIG_VERSION, Change, ExecutionBudget, FileEntry, IndexBuilder,
    LanguageEntry, LookupError, RepositoryError, ScanExecutionError, SnapshotLookup,
    SnapshotManifest, StorageError, lookup,
};
