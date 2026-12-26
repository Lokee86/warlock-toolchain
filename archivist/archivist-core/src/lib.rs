//! Core models, config, ignore rules, Markdown AST/chunker, state safety, and
//! hash-guarded atomic file transactions for Archivist.

pub mod config;
pub mod diagnostics;
pub mod filetxn;
pub mod ignore;
pub mod markdown;
pub mod model;
pub mod pathutil;
pub mod scan;
pub mod state;

pub use config::{CONFIG_FILES, Config, DEFAULT_INDEX_FILE, IoConfig};
pub use diagnostics::{ArchivistError, Diagnostic, Severity};
pub use filetxn::{
    AppliedReceipt, WriteMode, WriteOptions, apply_updates, apply_updates_with_options,
    recover_pending_txn, sha256_hex,
};
pub use ignore::{IGNORE_FILE_NAME, IgnoreMatcher};
pub use markdown::{
    Heading, LinkKind, MarkdownLink, ParsedDocument, SectionChunk, github_slug,
    is_historical_document, parse_markdown, prose_lines,
};
pub use model::{DocsTree, FileUpdate, FolderInfo, IndexEntry, ReconcileResult};
pub use pathutil::{
    StateLock, clean_path, create_state_dir_all, ensure_state_dir_ignored, normalize_rel_path,
    reject_symlink_path, state_root, verify_no_symlink_components,
};
pub use scan::scan_docs_tree;
