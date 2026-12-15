//! Authored codemaps, in-process Arcana verification, and reverse-index
//! projections for Archivist.

pub mod arcana_verify;
pub mod codemap;
pub mod reverse_index;

pub use arcana_verify::verify_against_arcana;
pub use codemap::{CodeTarget, CodemapEntry, extract_codemap_entries, parse_code_target};
pub use reverse_index::ReverseIndex;
