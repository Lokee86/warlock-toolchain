//! The only bridge between records from arcana-index and arcana-graph views.
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use arcana_graph::projection::{
    CompactPass, EdgeRef, NodeRef, NodeReference, ProjectionError, RecordCounts, SourceIdentity,
    SpanRef, UnresolvedRef,
};
use arcana_index::reader::{Event, Pass, SnapshotMetadata};
use arcana_index::{FactRecord, NodeRecord, SourceSpan, StorageError};

use crate::repository_store::{
    CompactRepositoryBuild, CompactRepositoryDelta, RepositoryStoreFile,
};

#[derive(Debug)]
pub(super) enum InputError {
    Index(StorageError),
    Graph(ProjectionError),
    Attributes(serde_json::Error),
}

impl From<StorageError> for InputError {
    fn from(e: StorageError) -> Self {
        Self::Index(e)
    }
}
impl From<ProjectionError> for InputError {
    fn from(e: ProjectionError) -> Self {
        Self::Graph(e)
    }
}
impl From<InputError> for io::Error {
    fn from(e: InputError) -> Self {
        match e {
            InputError::Index(StorageError::Io(e)) => e,
            InputError::Index(e) => Self::new(io::ErrorKind::InvalidData, e),
            InputError::Graph(e) => Self::new(io::ErrorKind::InvalidData, e),
            InputError::Attributes(e) => Self::new(io::ErrorKind::InvalidData, e),
        }
    }
}

pub(super) fn full(
    input: &SnapshotMetadata,
    languages: &mut BTreeMap<String, String>,
) -> Result<(CompactRepositoryBuild, Vec<String>), InputError> {
    let mut pass = CompactPass::new();
    nodes(input, None, &mut pass, languages)?;
    pass.finish_node_pass()?;
    relations(input, None, &mut pass, None)?;
    Ok(pass.finish()?)
}

pub(super) fn delta(
    input: &SnapshotMetadata,
    changed: &[String],
    base: &mut RepositoryStoreFile,
    languages: &mut BTreeMap<String, String>,
) -> Result<(CompactRepositoryDelta, Vec<String>), InputError> {
    let selected = changed.iter().cloned().collect();
    let mut pass = CompactPass::new();
    nodes(input, Some(&selected), &mut pass, languages)?;
    pass.finish_delta_node_pass()?;
    relations(input, Some(&selected), &mut pass, Some(base))?;
    Ok(pass.finish_delta()?)
}

fn nodes(
    input: &SnapshotMetadata,
    selected: Option<&BTreeSet<String>>,
    pass: &mut CompactPass,
    languages: &mut BTreeMap<String, String>,
) -> Result<bool, InputError> {
    input.visit(Pass::Nodes, selected, |event| {
        match event {
            Event::Counts {
                nodes,
                edges,
                unresolved,
            } => pass.reserve_object(RecordCounts {
                nodes,
                edges,
                unresolved,
            })?,
            Event::Record(FactRecord::Node(record)) => {
                // A file fact can refine its adapter family (for example C vs. C++).
                if record.kind == "file"
                    && selected.is_none_or(|files| files.contains(&record.path))
                    && let Some(label) = record
                        .attributes
                        .as_ref()
                        .and_then(|a| a.get("language"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    && let Some(language) = languages.get_mut(&record.path)
                {
                    label.clone_into(language);
                }
                node(pass, &record)?;
            }
            _ => {
                return Err(
                    ProjectionError::Malformed("unexpected relation during node pass").into(),
                );
            }
        }
        Ok(())
    })
}

fn node(pass: &mut CompactPass, record: &NodeRecord) -> Result<(), InputError> {
    let attributes = record
        .attributes
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()
        .map_err(InputError::Attributes)?;
    pass.ingest_node(NodeRef {
        attributes: attributes.as_deref(),
        content_id: record
            .content_id
            .as_deref()
            .map(SourceIdentity::parse)
            .transpose()?,
        id: SourceIdentity::parse(&record.id)?,
        kind: &record.kind,
        name: &record.name,
        owner: record.owner.as_deref(),
        path: &record.path,
        qualified_name: &record.qualified_name,
        span: record.span.as_ref().map(span),
    })?;
    Ok(())
}

fn relations(
    input: &SnapshotMetadata,
    selected: Option<&BTreeSet<String>>,
    pass: &mut CompactPass,
    mut base: Option<&mut RepositoryStoreFile>,
) -> Result<bool, InputError> {
    input.visit(Pass::Relations, selected, |event| {
        match event {
            Event::Counts {
                nodes,
                edges,
                unresolved,
            } => pass.reserve_relation_object(RecordCounts {
                nodes,
                edges,
                unresolved,
            })?,
            Event::Record(FactRecord::Edge(record)) => {
                let edge = EdgeRef {
                    owner: record.owner.as_deref(),
                    relation: &record.relation,
                    source: reference(&record.source)?,
                    target: reference(&record.target)?,
                    span: record.span.as_ref().map(span),
                };
                match base.as_deref_mut() {
                    Some(base) => pass.ingest_edge_with_base(edge, base)?,
                    None => pass.ingest_edge(edge)?,
                }
            }
            Event::Record(FactRecord::Unresolved(record)) => {
                let unresolved = UnresolvedRef {
                    candidate_name: record.candidate_name.as_deref(),
                    candidate_namespace: record.candidate_namespace.as_deref(),
                    expression: &record.expression,
                    owner: record.owner.as_deref(),
                    reason: &record.reason,
                    relation: &record.relation,
                    source: reference(&record.source)?,
                    span: record.span.as_ref().map(span),
                };
                match base.as_deref_mut() {
                    Some(base) => pass.ingest_unresolved_with_base(unresolved, base)?,
                    None => pass.ingest_unresolved(unresolved)?,
                }
            }
            _ => {
                return Err(
                    ProjectionError::Malformed("unexpected node during relationship pass").into(),
                );
            }
        }
        Ok(())
    })
}

fn reference(id: &str) -> Result<NodeReference, ProjectionError> {
    Ok(NodeReference::Identity(SourceIdentity::parse(id)?))
}

fn span(value: &SourceSpan) -> SpanRef<'_> {
    SpanRef {
        path: &value.path,
        start_line: value.start_line,
        start_column: value.start_column,
        end_line: value.end_line,
        end_column: value.end_column,
    }
}
