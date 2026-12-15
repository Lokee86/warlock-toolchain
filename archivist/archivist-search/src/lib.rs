//! Pure-Rust section-ranked BM25 Markdown search and bounded line-range reader
//! for Archivist (inspired by `gg-docs`, with zero external DB dependencies).

pub mod get;
pub mod index;
pub mod search;

pub use get::{LineSlice, read_lines};
pub use index::{IndexedDocument, MAX_DOC_BYTES, RefreshStats, SearchIndex};
pub use search::{SearchHit, tokenize_query};
