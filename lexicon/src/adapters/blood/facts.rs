//! Fact accumulation for the Blood adapter.
//!
//! Modeled on the Rust adapter's fact table: nodes, edges, and unresolved
//! records are deduplicated by deterministic keys so merged parallel output is
//! identical to serial output.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::{
    EdgeRecord, FactRecord, NodeRecord, SourceSpan, UnresolvedRecord,
    content_id as lexicon_content_id, node_id,
};

use super::model::Span;

pub(crate) const LANGUAGE: &str = "blood";

pub(crate) struct Facts {
    pub(crate) nodes: BTreeMap<String, NodeRecord>,
    pub(crate) edges: BTreeMap<String, EdgeRecord>,
    pub(crate) unresolved: BTreeMap<String, UnresolvedRecord>,
    seen_dataflow: BTreeSet<String>,
}

impl Facts {
    pub(crate) fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            edges: BTreeMap::new(),
            unresolved: BTreeMap::new(),
            seen_dataflow: BTreeSet::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_node(
        &mut self,
        kind: &str,
        canonical: &str,
        name: &str,
        path: &str,
        qualified_name: &str,
        owner: Option<&str>,
        content_id: Option<String>,
        span: Option<SourceSpan>,
        attributes: BTreeMap<String, Value>,
    ) -> String {
        let id = stable_id(kind, canonical);
        let record = NodeRecord {
            attributes: (!attributes.is_empty())
                .then(|| Value::Object(attributes.into_iter().collect())),
            content_id,
            id: id.clone(),
            kind: kind.into(),
            name: name.into(),
            owner: owner.map(str::to_string),
            path: path.into(),
            qualified_name: qualified_name.into(),
            span,
        };
        self.nodes.entry(id.clone()).or_insert(record);
        id
    }

    pub(crate) fn add_edge(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        span: Option<SourceSpan>,
        owner: Option<&str>,
    ) {
        let record = EdgeRecord {
            attributes: None,
            owner: owner.map(str::to_string),
            relation: relation.into(),
            source: source.into(),
            span,
            target: target.into(),
        };
        self.edges.entry(edge_key(&record)).or_insert(record);
    }

    pub(crate) fn add_edge_with_attributes(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        span: Option<SourceSpan>,
        owner: Option<&str>,
        attributes: BTreeMap<String, Value>,
    ) {
        let record = EdgeRecord {
            attributes: Some(Value::Object(attributes.into_iter().collect())),
            owner: owner.map(str::to_string),
            relation: relation.into(),
            source: source.into(),
            span,
            target: target.into(),
        };
        self.edges.entry(edge_key(&record)).or_insert(record);
    }

    pub(crate) fn add_dataflow_edge(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        span: Option<SourceSpan>,
        owner: Option<&str>,
    ) {
        let key = format!("{source}\0{target}\0{relation}");
        if !self.seen_dataflow.insert(key) {
            return;
        }
        self.add_edge(source, target, relation, span, owner);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_unresolved(
        &mut self,
        source: &str,
        relation: &str,
        expression: &str,
        reason: &str,
        span: Option<SourceSpan>,
        owner: Option<&str>,
        candidate_name: Option<String>,
        candidate_namespace: Option<String>,
    ) {
        let record = UnresolvedRecord {
            attributes: None,
            candidate_name,
            candidate_namespace,
            expression: expression.into(),
            owner: owner.map(str::to_string),
            reason: reason.into(),
            relation: relation.into(),
            source: source.into(),
            span,
        };
        self.unresolved
            .entry(unresolved_key(&record))
            .or_insert(record);
    }

    /// Merges a worker fragment. Keys already include every distinguishing
    /// field, so union preserves deterministic dedup semantics.
    pub(crate) fn merge(&mut self, other: Facts) {
        for (key, value) in other.nodes {
            self.nodes.entry(key).or_insert(value);
        }
        for (key, value) in other.edges {
            self.edges.entry(key).or_insert(value);
        }
        for (key, value) in other.unresolved {
            self.unresolved.entry(key).or_insert(value);
        }
        self.seen_dataflow.extend(other.seen_dataflow);
    }

    pub(crate) fn into_records(self) -> Vec<FactRecord> {
        self.nodes
            .into_values()
            .map(FactRecord::Node)
            .chain(self.edges.into_values().map(FactRecord::Edge))
            .chain(self.unresolved.into_values().map(FactRecord::Unresolved))
            .collect()
    }
}

pub(crate) fn stable_id(kind: &str, canonical: &str) -> String {
    node_id(LANGUAGE, kind, canonical)
}

pub(crate) fn content_id(content: &[u8]) -> String {
    lexicon_content_id(content)
}

/// Converts an extracted span into the published 1-based span shape.
pub(crate) fn source_span(span: Span, path: &str) -> SourceSpan {
    SourceSpan {
        start_line: span.start_line as u64,
        start_column: (span.start_column + 1) as u64,
        end_line: span.end_line as u64,
        end_column: (span.end_column + 1) as u64,
        path: path.to_string(),
    }
}

fn edge_key(value: &EdgeRecord) -> String {
    format!(
        "{}\0{}\0{}\0{}\0{}",
        value.source,
        value.target,
        value.relation,
        span_key(value.span.as_ref()),
        value
            .attributes
            .as_ref()
            .map_or(String::new(), Value::to_string)
    )
}

fn unresolved_key(value: &UnresolvedRecord) -> String {
    format!(
        "{}\0{}\0{}\0{}\0{}\0{}",
        value.source,
        value.relation,
        value.expression,
        value.reason,
        span_key(value.span.as_ref()),
        value.candidate_name.as_deref().unwrap_or_default()
    )
}

fn span_key(value: Option<&SourceSpan>) -> String {
    format!(
        "{}\0{:08}\0{:08}\0{:08}\0{:08}",
        value.map_or_else(String::new, |span| span.path.clone()),
        value.map_or(0, |span| span.start_line),
        value.map_or(0, |span| span.start_column),
        value.map_or(0, |span| span.end_line),
        value.map_or(0, |span| span.end_column),
    )
}
