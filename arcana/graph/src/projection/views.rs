//! Borrowed inputs to the compact repository builder. No storage codec dependency.
use super::SourceIdentity;
use crate::repository::NodeKey;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpanRef<'a> {
    pub path: &'a str,
    pub start_line: u64,
    pub start_column: u64,
    pub end_line: u64,
    pub end_column: u64,
}

pub struct NodeRef<'a> {
    pub attributes: Option<&'a [u8]>,
    pub content_id: Option<SourceIdentity>,
    pub id: SourceIdentity,
    pub kind: &'a str,
    pub name: &'a str,
    pub owner: Option<&'a str>,
    pub path: &'a str,
    pub qualified_name: &'a str,
    pub span: Option<SpanRef<'a>>,
}

pub struct EdgeRef<'a> {
    pub owner: Option<&'a str>,
    pub relation: &'a str,
    pub source: NodeReference,
    pub span: Option<SpanRef<'a>>,
    pub target: NodeReference,
}

pub struct UnresolvedRef<'a> {
    pub candidate_name: Option<&'a str>,
    pub candidate_namespace: Option<&'a str>,
    pub expression: &'a str,
    pub owner: Option<&'a str>,
    pub reason: &'a str,
    pub relation: &'a str,
    pub source: NodeReference,
    pub span: Option<SpanRef<'a>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RecordCounts {
    pub nodes: usize,
    pub edges: usize,
    pub unresolved: usize,
}

impl RecordCounts {
    pub fn checked_add(self, other: Self) -> Option<Self> {
        Some(Self {
            nodes: self.nodes.checked_add(other.nodes)?,
            edges: self.edges.checked_add(other.edges)?,
            unresolved: self.unresolved.checked_add(other.unresolved)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeReference {
    Identity(SourceIdentity),
    Key(NodeKey),
}
