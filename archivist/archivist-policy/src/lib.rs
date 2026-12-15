//! Frontmatter schema validation, repo-local documentation policy engine, and
//! incremental validation cache for Archivist.

pub mod cache;
pub mod frontmatter;
pub mod policy;

pub use cache::ValidationCache;
pub use frontmatter::{
    FrontmatterFormat, ParsedFrontmatter, normalize_frontmatter, parse_frontmatter,
    validate_frontmatter,
};
pub use policy::{DocumentPolicy, SectionRule, evaluate_document};
