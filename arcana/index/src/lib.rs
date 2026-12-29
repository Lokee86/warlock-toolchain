//! Prepare immutable semantic snapshots and open explicit index selections.
//! Only the Arcana facade can commit a repository generation.

pub mod config;
pub mod interstack;
pub mod lookup;
pub mod reader;
pub mod repository;
pub mod scan;
pub mod scope;
pub mod storage;

pub use config::{ANALYSIS_CONFIG_ID, CONFIG_VERSION};
pub use lexicon::{self, *};
pub use lookup::{
    DEFAULT_GREP_LIMIT, FindFilter, GrepGroup, GrepHit, GrepOptions, GrepResult, GrepSymbolRef,
    GrepTruncated, LookupDirection, LookupEdge, LookupError, LookupNode, LookupReference,
    LookupUnresolved, MAX_GREP_LIMIT, SnapshotLookup,
};
pub use repository::{IGNORE_FILE_NAME, IgnorePolicy, RepositoryError, ignored_directory};
pub use scan::{
    AnalysisPlan, Change, ExecutionBudget, ExecutionPlan, IndexBuilder, LanguageResult,
    PlanningInput, PreparedScan, ScanExecutionError, ScanPlan, assemble_manifest,
    execute_analysis_plans, execution_plan, execution_plan_with_limits, logical_shard_count,
    plan_scan,
};
pub use scope::build_analysis_scope;
pub use storage::{
    Analysis, FactObject, FileEntry, GcOptions, GcPlan, GcResult, IncrementalScope, LanguageEntry,
    SnapshotManifest, SourceFile, StorageError, Store, decode_node_facts, decode_object,
    encode_object, object_id, snapshot_bytes, snapshot_id,
};
