mod analysis_run;
mod assembly;
mod budget;
mod direct;
mod engine;
mod engine_support;
mod execute;
mod execute_error;
mod execution;
mod initialize;
mod legacy;
mod legacy_parse;
mod legacy_wire;
mod model;
mod planner;
mod planner_changes;
pub(crate) mod python_config;
mod python_scope;
mod rebuild;
mod script_scope;
mod sources;
mod transaction;

pub use assembly::assemble_manifest;
pub use budget::ExecutionBudget;
pub use engine::{ScanEngine, ScanReport};
pub use execute::execute_analysis_plans;
pub use execute_error::ScanExecutionError;
pub use execution::{
    ExecutionPlan, execution_plan, execution_plan_with_limits, logical_shard_count,
};
pub use model::{
    AnalysisPlan, Change, LanguageResult, PlanningInput, PublicationTransaction, ScanPlan,
};
pub use planner::plan_scan;

/// A cancelled refresh can still have completed a prior pending publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanOutcome {
    Completed(ScanReport),
    Cancelled { recovered: Option<String> },
}
