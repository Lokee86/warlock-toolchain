use std::collections::{BTreeMap, BTreeSet};

use crate::repository_store::{CompactEdgeRecord, CompactRepositoryBuild, CompactUnresolvedRecord};
use crate::synthetic::{Edge, EdgeKind, GraphDataset, NodeId};

use super::{
    NodeFact, NodeKey, RepositoryCompileError, RepositoryFacts, edge_kind_to_relation,
    relation_to_edge_kind,
};

/// Dense graph state compiled without cloning catalogue metadata or unresolved
/// reference payloads. Dense node ID is the index into `node_keys`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompiledRepositoryGraph {
    pub dataset: GraphDataset,
    pub node_keys: Vec<NodeKey>,
}

impl CompiledRepositoryGraph {
    pub fn node_id(&self, key: NodeKey) -> Option<NodeId> {
        self.node_keys
            .binary_search(&key)
            .ok()
            .and_then(|index| u32::try_from(index).ok())
            .map(NodeId)
    }
}

pub fn compile_repository_graph(
    facts: &RepositoryFacts,
) -> Result<CompiledRepositoryGraph, RepositoryCompileError> {
    let nodes = unique_nodes(&facts.nodes)?;
    let node_ids = dense_node_ids(nodes.keys().copied())?;
    let node_keys = node_ids.keys().copied().collect();
    let edges = compile_edges(&facts.edges, |key| node_ids.get(&key).copied())?;

    for reference in &facts.unresolved {
        if !node_ids.contains_key(&reference.source) {
            return Err(RepositoryCompileError::MissingUnresolvedSource {
                key: reference.source,
            });
        }
    }

    finish(node_keys, edges)
}

#[doc(hidden)]
pub fn compile_compact_repository_graph(
    build: &CompactRepositoryBuild,
) -> Result<CompiledRepositoryGraph, RepositoryCompileError> {
    let node_keys = build.nodes.iter().map(|node| node.key).collect::<Vec<_>>();
    let edges = compile_compact_edges(build)?;

    for reference in &build.unresolved {
        if build.node_id(reference.source).is_none() {
            return Err(RepositoryCompileError::MissingUnresolvedSource {
                key: reference.source,
            });
        }
    }

    finish(node_keys, edges)
}

/// Compiles a compact repository build while skipping edges or unresolved
/// references whose endpoints are missing from the node table, returning
/// human-readable warnings naming the file and relation for each skipped record.
#[doc(hidden)]
pub fn compile_compact_repository_graph_with_warnings(
    build: &CompactRepositoryBuild,
) -> Result<(CompiledRepositoryGraph, Vec<String>), RepositoryCompileError> {
    let node_keys = build.nodes.iter().map(|node| node.key).collect::<Vec<_>>();
    let mut warnings = Vec::new();
    let mut seen_warnings = BTreeSet::new();
    let mut graph_edges = Vec::with_capacity(build.edges.len());

    for edge in &build.edges {
        match (build.node_id(edge.source), build.node_id(edge.target)) {
            (Some(source), Some(target)) => {
                graph_edges.push(Edge {
                    source,
                    target,
                    kind: EdgeKind(edge.relation_code),
                });
            }
            (source, target) => {
                let warning = format_skipped_edge_warning(build, edge, source, target);
                if seen_warnings.insert(warning.clone()) {
                    warnings.push(warning);
                }
            }
        }
    }
    canonicalize_graph_edges(&mut graph_edges);

    for reference in &build.unresolved {
        if build.node_id(reference.source).is_none() {
            let warning = format_skipped_unresolved_warning(build, reference);
            if seen_warnings.insert(warning.clone()) {
                warnings.push(warning);
            }
        }
    }

    let compiled = finish(node_keys, graph_edges)?;
    Ok((compiled, warnings))
}

fn format_skipped_edge_warning(
    build: &CompactRepositoryBuild,
    edge: &CompactEdgeRecord,
    source: Option<NodeId>,
    target: Option<NodeId>,
) -> String {
    let missing = match (source, target) {
        (None, None) => "source and target endpoints",
        (None, Some(_)) => "source endpoint",
        (Some(_), None) => "target endpoint",
        (Some(_), Some(_)) => "endpoint",
    };
    let relation = edge_kind_to_relation(EdgeKind(edge.relation_code))
        .map(|kind| kind.as_str())
        .unwrap_or("unknown");
    let location = edge_location(build, edge, source, target);
    format!(
        "skipped edge with missing {missing}: file={location} relation={relation} source={:?} target={:?}",
        edge.source, edge.target
    )
}

fn edge_location(
    build: &CompactRepositoryBuild,
    edge: &CompactEdgeRecord,
    source: Option<NodeId>,
    target: Option<NodeId>,
) -> String {
    if let Some(span) = edge.span
        && let Ok(path) = build.strings.get(span.path)
        && !path.is_empty()
    {
        if span.start_line > 0 {
            return format!("{path}:{}", span.start_line);
        }
        return path.to_owned();
    }
    for id in [source, target].into_iter().flatten() {
        if let Some(node) = build.nodes.get(id.0 as usize)
            && let Ok(path) = build.strings.get(node.path)
            && !path.is_empty()
        {
            return path.to_owned();
        }
    }
    "<unknown>".to_owned()
}

fn format_skipped_unresolved_warning(
    build: &CompactRepositoryBuild,
    reference: &CompactUnresolvedRecord,
) -> String {
    let relation = edge_kind_to_relation(EdgeKind(reference.relation_code))
        .map(|kind| kind.as_str())
        .unwrap_or("unknown");
    let location = reference
        .span
        .and_then(|span| {
            let path = build.strings.get(span.path).ok()?;
            if path.is_empty() {
                return None;
            }
            if span.start_line > 0 {
                Some(format!("{path}:{}", span.start_line))
            } else {
                Some(path.to_owned())
            }
        })
        .unwrap_or_else(|| "<unknown>".to_owned());
    format!(
        "skipped unresolved reference with missing source endpoint: file={location} relation={relation} source={:?}",
        reference.source
    )
}

fn dense_node_ids(
    keys: impl Iterator<Item = NodeKey>,
) -> Result<BTreeMap<NodeKey, NodeId>, RepositoryCompileError> {
    keys.enumerate()
        .map(|(index, key)| {
            u32::try_from(index)
                .map(|value| (key, NodeId(value)))
                .map_err(|_| RepositoryCompileError::NodeIdOverflow)
        })
        .collect()
}

fn compile_edges(
    edges: &[super::EdgeFact],
    mut node_id: impl FnMut(NodeKey) -> Option<NodeId>,
) -> Result<Vec<Edge>, RepositoryCompileError> {
    let mut graph_edges = Vec::with_capacity(edges.len());
    for edge in edges {
        graph_edges.push(Edge {
            source: node_id(edge.source)
                .ok_or(RepositoryCompileError::MissingEdgeEndpoint { key: edge.source })?,
            target: node_id(edge.target)
                .ok_or(RepositoryCompileError::MissingEdgeEndpoint { key: edge.target })?,
            kind: relation_to_edge_kind(&edge.relation),
        });
    }
    canonicalize_graph_edges(&mut graph_edges);
    Ok(graph_edges)
}

fn compile_compact_edges(
    build: &CompactRepositoryBuild,
) -> Result<Vec<Edge>, RepositoryCompileError> {
    let mut graph_edges = Vec::with_capacity(build.edges.len());
    for edge in &build.edges {
        graph_edges.push(Edge {
            source: build
                .node_id(edge.source)
                .ok_or(RepositoryCompileError::MissingEdgeEndpoint { key: edge.source })?,
            target: build
                .node_id(edge.target)
                .ok_or(RepositoryCompileError::MissingEdgeEndpoint { key: edge.target })?,
            kind: EdgeKind(edge.relation_code),
        });
    }
    canonicalize_graph_edges(&mut graph_edges);
    Ok(graph_edges)
}

fn canonicalize_graph_edges(edges: &mut Vec<Edge>) {
    edges.sort_unstable();
    edges.dedup();
}

fn finish(
    node_keys: Vec<NodeKey>,
    edges: Vec<Edge>,
) -> Result<CompiledRepositoryGraph, RepositoryCompileError> {
    let node_count =
        u32::try_from(node_keys.len()).map_err(|_| RepositoryCompileError::NodeIdOverflow)?;
    Ok(CompiledRepositoryGraph {
        dataset: GraphDataset { node_count, edges },
        node_keys,
    })
}

fn unique_nodes(
    nodes: &[NodeFact],
) -> Result<BTreeMap<NodeKey, &NodeFact>, RepositoryCompileError> {
    let mut unique = BTreeMap::new();
    for node in nodes {
        if let Some(previous) = unique.get(&node.key)
            && *previous != node
        {
            return Err(RepositoryCompileError::DuplicateConflictingNode { key: node.key });
        }
        unique.entry(node.key).or_insert(node);
    }
    Ok(unique)
}

#[cfg(test)]
#[path = "graph_compile_tests.rs"]
mod tests;
