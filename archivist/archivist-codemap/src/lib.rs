//! Authored codemaps, in-process Arcana verification, and reverse-index
//! projections for Archivist.

pub mod arcana_verify;
pub mod codemap;
pub mod coverage;
pub mod reverse_index;

pub use arcana_verify::{CodemapCandidate, recommend_codemap_targets, verify_against_arcana};
pub use codemap::{
    CodeTarget, CodemapEntry, extract_codemap_entries, parse_code_target, rewrite_codemap_block,
    verify_codemap_paths_on_disk,
};
pub use coverage::check_workspace_coverage;
pub use reverse_index::ReverseIndex;
