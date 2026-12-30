use std::fmt;
use std::sync::Arc;

use crate::{EdgeRecord, NodeRecord, StorageError, UnresolvedRecord};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindFilter {
    pub language: Option<String>,
    pub kind: Option<String>,
    pub path: Option<String>,
    pub include_locals: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LookupNode {
    pub languages: Vec<String>,
    pub node: NodeRecord,
}

impl LookupNode {
    pub fn primary_language(&self) -> &str {
        self.languages
            .first()
            .map(String::as_str)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LookupDirection {
    Outgoing,
    Incoming,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LookupEdge {
    pub language: String,
    pub direction: LookupDirection,
    pub edge: EdgeRecord,
    pub source: Option<LookupNode>,
    pub target: Option<LookupNode>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LookupUnresolved {
    pub language: String,
    pub record: UnresolvedRecord,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LookupReference {
    Edge(Box<LookupEdge>),
    Unresolved(Box<LookupUnresolved>),
}

#[derive(Debug)]
pub enum LookupError {
    Storage(StorageError),
    NotFound(String),
    RelationshipsNotLoaded,
    Ambiguous {
        selector: String,
        candidates: Vec<String>,
    },
}

impl fmt::Display for LookupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => error.fmt(formatter),
            Self::NotFound(selector) => write!(formatter, "Arcana node not found: {selector:?}"),
            Self::RelationshipsNotLoaded => {
                write!(
                    formatter,
                    "Arcana lookup was loaded without relationship evidence"
                )
            }
            Self::Ambiguous {
                selector,
                candidates,
            } => write!(
                formatter,
                "Arcana node selector {selector:?} is ambiguous: {}",
                candidates.join(", ")
            ),
        }
    }
}

impl std::error::Error for LookupError {}

impl From<StorageError> for LookupError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

#[derive(Debug, Clone)]
pub struct SnapshotLookup {
    pub(super) snapshot_id: String,
    pub(super) nodes: Arc<Vec<LookupNode>>,
    pub(super) edges: Vec<StoredEdge>,
    pub(super) unresolved: Vec<StoredUnresolved>,
    pub(super) relationships_loaded: bool,
    pub(super) source_files: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub(super) struct StoredEdge {
    pub(super) language: String,
    pub(super) record: EdgeRecord,
}

#[derive(Debug, Clone)]
pub(super) struct StoredUnresolved {
    pub(super) language: String,
    pub(super) record: UnresolvedRecord,
}

impl SnapshotLookup {
    pub(super) fn node(&self, id: &str) -> Option<&LookupNode> {
        let index = self
            .nodes
            .binary_search_by(|entry| entry.node.id.as_str().cmp(id))
            .ok()?;
        Some(&self.nodes[index])
    }

    pub(super) fn validate_sources(&self) -> Result<(), LookupError> {
        for edge in &self.edges {
            if self.node(&edge.record.source).is_none() {
                return Err(crate::StorageError::Operation(format!(
                    "lookup edge has unknown source {}",
                    edge.record.source
                ))
                .into());
            }
        }
        for unresolved in &self.unresolved {
            if self.node(&unresolved.record.source).is_none() {
                return Err(crate::StorageError::Operation(format!(
                    "lookup unresolved record has unknown source {}",
                    unresolved.record.source
                ))
                .into());
            }
        }
        Ok(())
    }

    pub(super) fn sort_evidence(&mut self) {
        self.edges.sort_by(|left, right| {
            left.record
                .source
                .cmp(&right.record.source)
                .then_with(|| left.record.target.cmp(&right.record.target))
                .then_with(|| left.record.relation.cmp(&right.record.relation))
                .then_with(|| left.language.cmp(&right.language))
        });
        self.unresolved.sort_by(|left, right| {
            left.record
                .source
                .cmp(&right.record.source)
                .then_with(|| left.record.relation.cmp(&right.record.relation))
                .then_with(|| left.record.expression.cmp(&right.record.expression))
                .then_with(|| left.language.cmp(&right.language))
        });
    }
}
