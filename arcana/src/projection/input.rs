//! The only bridge between records from arcana-index and arcana-graph views.
use super::origins::Metadata;
use std::collections::BTreeSet;
use std::io;

use arcana_graph::projection::{
    CompactPass, EdgeRef, NodeRef, NodeReference, ProjectionError, RecordCounts, SourceIdentity,
    SpanRef, UnresolvedRef,
};
use arcana_index::reader::{Event, Pass, SnapshotMetadata};
use arcana_index::{FactRecord, NodeRecord, SourceSpan, StorageError};

use crate::repository::{NodeKey, normalize_repository_path};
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
    metadata: &mut Metadata,
) -> Result<(CompactRepositoryBuild, Vec<String>), InputError> {
    let mut pass = CompactPass::new();
    nodes(input, None, &mut pass, metadata)?;
    pass.finish_node_pass()?;
    relations(input, None, &mut pass, None)?;
    Ok(pass.finish()?)
}

pub(super) fn delta(
    input: &SnapshotMetadata,
    changed: &[String],
    base: &mut RepositoryStoreFile,
    metadata: &mut Metadata,
) -> Result<(CompactRepositoryDelta, Vec<String>), InputError> {
    let selected = changed.iter().cloned().collect();
    let mut pass = CompactPass::new();
    // A packed rewrite removes every graph contribution owned by these files.
    // Some of those records live in unchanged shared index objects.
    let owned = base
        .owned_node_keys(changed)
        .map_err(ProjectionError::from)?;
    input.visit_shared(Pass::Nodes, |fact| {
        if let FactRecord::Node(record) = fact
            && owns(&owned, &record.id)?
        {
            node(&mut pass, &record)?;
        }
        Ok::<_, InputError>(())
    })?;
    nodes(input, Some(&selected), &mut pass, metadata)?;
    pass.finish_delta_node_pass()?;
    input.visit_shared(Pass::Relations, |fact| {
        if shared_relation(&fact, &selected, &owned, base)? {
            relation(fact, &mut pass, Some(base))?;
        }
        Ok::<_, InputError>(())
    })?;
    relations(input, Some(&selected), &mut pass, Some(base))?;
    Ok(pass.finish_delta()?)
}

fn nodes(
    input: &SnapshotMetadata,
    selected: Option<&BTreeSet<String>>,
    pass: &mut CompactPass,
    metadata: &mut Metadata,
) -> Result<bool, InputError> {
    input.visit_indexed(Pass::Nodes, selected, |ordinal, event| {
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
                    && let Some(language) = metadata.languages.get_mut(&record.path)
                {
                    label.clone_into(language);
                }
                metadata.origins.record(ordinal, &record)?;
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
            Event::Record(fact) => relation(fact, pass, base.as_deref_mut())?,
        }
        Ok(())
    })
}

fn owns(owned: &[NodeKey], id: &str) -> Result<bool, ProjectionError> {
    Ok(owned
        .binary_search(&SourceIdentity::parse(id)?.node_key())
        .is_ok())
}

// Match the packed store's span, source, then target ownership order. An
// incoming edge from a different file stays with its source during a rewrite.
fn shared_relation(
    fact: &FactRecord,
    paths: &BTreeSet<String>,
    owned: &[NodeKey],
    base: &mut RepositoryStoreFile,
) -> Result<bool, ProjectionError> {
    if let Some(span) = fact.span() {
        let path =
            normalize_repository_path(&span.path).map_err(|_| ProjectionError::InvalidPath {
                field: "span",
                path: span.path.clone(),
            })?;
        return Ok(paths.contains(&path));
    }
    match fact {
        FactRecord::Edge(edge) => {
            if owns(owned, &edge.source)? {
                return Ok(true);
            }
            Ok(owns(owned, &edge.target)?
                && base
                    .node_owner_path(SourceIdentity::parse(&edge.source)?.node_key())?
                    .is_none())
        }
        FactRecord::Unresolved(record) => owns(owned, &record.source),
        FactRecord::Node(_) => Err(ProjectionError::Malformed(
            "unexpected node in shared relations",
        )),
    }
}

fn relation(
    fact: FactRecord,
    pass: &mut CompactPass,
    base: Option<&mut RepositoryStoreFile>,
) -> Result<(), InputError> {
    match fact {
        FactRecord::Edge(record) => {
            let edge = EdgeRef {
                owner: record.owner.as_deref(),
                relation: &record.relation,
                source: reference(&record.source)?,
                target: reference(&record.target)?,
                span: record.span.as_ref().map(span),
            };
            match base {
                Some(base) => pass.ingest_edge_with_base(edge, base)?,
                None => pass.ingest_edge(edge)?,
            }
        }
        FactRecord::Unresolved(record) => {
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
            match base {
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
