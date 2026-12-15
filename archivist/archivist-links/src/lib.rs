//! Recursive INDEX.md reconciliation, local link/fragment validation & repair,
//! link-aware moves, and hash-guarded undo ledger for Archivist.

pub mod index;
pub mod moves;
pub mod review;
pub mod validate;

pub use index::plan_indexes;
pub use moves::plan_move;
pub use review::{ReviewItem, ReviewLedger, ReviewQueue, UndoBackup, UndoEntry};
pub use validate::{plan_link_repairs, validate_links};
