//! Rust binding for the vendored [tree-sitter-blood][] grammar.
//!
//! The C sources under `src/` are pinned to the upstream revision recorded in
//! `UPSTREAM_REV`. See `README.md` for provenance and licensing details.
//!
//! [tree-sitter-blood]: https://github.com/anomalyco/tree-sitter-blood

use tree_sitter_language::LanguageFn;

extern "C" {
    fn tree_sitter_blood() -> *const ();
}

/// The tree-sitter [`LanguageFn`] for the Blood grammar.
pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_blood) };

/// The content of the `node-types.json` file for this grammar.
pub const NODE_TYPES: &str = include_str!("../node-types.json");

/// The pinned upstream commit of `anomalyco/tree-sitter-blood` the C sources
/// were vendored from.
pub const UPSTREAM_REV: &str = "53868306130cb4039580b2d12bf9d57684f93ab8";
