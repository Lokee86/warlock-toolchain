use std::collections::VecDeque;
use std::fmt;

use crate::storage::Neighbor;
use crate::{EdgeKind, NodeId};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GraphPath {
    pub nodes: Vec<NodeId>,
    pub kinds: Vec<EdgeKind>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathSearchResult {
    pub paths: Vec<GraphPath>,
    /// Search stopped at the result limit with candidates left to explore.
    pub truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectedComponents {
    pub components: Vec<Vec<NodeId>>,
    /// Component index by dense node ID, or None for unselected nodes.
    pub component_of: Vec<Option<usize>>,
}

#[derive(Debug)]
pub enum TraversalError<E> {
    InvalidNode { node: NodeId, node_count: u32 },
    Source(E),
}

impl<E: fmt::Display> fmt::Display for TraversalError<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNode { node, node_count } => {
                write!(formatter, "node {} is outside {} nodes", node.0, node_count)
            }
            Self::Source(error) => error.fmt(formatter),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for TraversalError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidNode { .. } => None,
            Self::Source(error) => Some(error),
        }
    }
}

/// Minimum directed distance from any start, measured in edges.
/// Repeated starts are expanded once. Unreached nodes have no distance.
pub fn bfs_distances<E, F>(
    node_count: u32,
    starts: &[NodeId],
    max_depth: usize,
    mut neighbors: F,
) -> Result<Vec<Option<usize>>, TraversalError<E>>
where
    F: FnMut(NodeId) -> Result<Vec<Neighbor>, E>,
{
    let mut distances = vec![None; node_count as usize];
    let mut queue = VecDeque::new();
    for &start in starts {
        validate_node(start, node_count)?;
        if distances[start.0 as usize].is_none() {
            distances[start.0 as usize] = Some(0);
            queue.push_back(start);
        }
    }
    while let Some(node) = queue.pop_front() {
        let depth = distances[node.0 as usize].expect("queued nodes have a distance");
        if depth >= max_depth {
            continue;
        }
        for neighbor in neighbors(node).map_err(TraversalError::Source)? {
            validate_node(neighbor.node, node_count)?;
            let index = neighbor.node.0 as usize;
            if distances[index].is_none() {
                distances[index] = Some(depth + 1);
                queue.push_back(neighbor.node);
            }
        }
    }
    Ok(distances)
}

pub fn shortest_path<E, F>(
    node_count: u32,
    start: NodeId,
    target: NodeId,
    max_depth: usize,
    mut neighbors: F,
) -> Result<Option<GraphPath>, TraversalError<E>>
where
    F: FnMut(NodeId) -> Result<Vec<Neighbor>, E>,
{
    validate_node(start, node_count)?;
    validate_node(target, node_count)?;
    if start == target {
        return Ok(Some(GraphPath {
            nodes: vec![start],
            kinds: Vec::new(),
        }));
    }

    let mut depth = vec![None; node_count as usize];
    let mut parent = vec![None; node_count as usize];
    depth[start.0 as usize] = Some(0);
    let mut queue = VecDeque::from([start]);

    while let Some(node) = queue.pop_front() {
        let current_depth = depth[node.0 as usize].expect("queued nodes have a distance");
        if current_depth >= max_depth {
            continue;
        }
        for neighbor in neighbors(node).map_err(TraversalError::Source)? {
            validate_node(neighbor.node, node_count)?;
            let index = neighbor.node.0 as usize;
            if depth[index].is_some() {
                continue;
            }
            depth[index] = Some(current_depth + 1);
            parent[index] = Some((node, neighbor.kind));
            if neighbor.node == target {
                return Ok(Some(reconstruct_path(start, target, &parent)));
            }
            queue.push_back(neighbor.node);
        }
    }
    Ok(None)
}

/// Enumerate simple paths in depth-first neighbor order, up to `max_depth` edges.
///
/// Nodes cannot repeat within a path. Parallel edges preserve their kinds.
/// A path from a node to itself has zero edges. `truncated` means the result
/// limit stopped exploration, not that another complete path necessarily exists.
pub fn bounded_simple_paths<E, F>(
    node_count: u32,
    start: NodeId,
    target: NodeId,
    max_depth: usize,
    limit: usize,
    mut neighbors: F,
) -> Result<PathSearchResult, TraversalError<E>>
where
    F: FnMut(NodeId) -> Result<Vec<Neighbor>, E>,
{
    validate_node(start, node_count)?;
    validate_node(target, node_count)?;
    let mut paths = Vec::new();
    if limit == 0 {
        return Ok(PathSearchResult {
            paths,
            truncated: true,
        });
    }
    let mut path = GraphPath {
        nodes: vec![start],
        kinds: Vec::new(),
    };
    if start == target {
        return Ok(PathSearchResult {
            paths: vec![path],
            truncated: false,
        });
    }
    let mut visited = vec![false; node_count as usize];
    visited[start.0 as usize] = true;
    let mut stack = Vec::new();
    if max_depth > 0 {
        stack.push(
            neighbors(start)
                .map_err(TraversalError::Source)?
                .into_iter(),
        );
    }
    // Each frame retains the remaining outgoing edges of one node on the path.
    while let Some(frame) = stack.last_mut() {
        let Some(edge) = frame.next() else {
            stack.pop();
            let node = path.nodes.pop().expect("each frame has a node");
            visited[node.0 as usize] = false;
            path.kinds.pop();
            continue;
        };
        validate_node(edge.node, node_count)?;
        let index = edge.node.0 as usize;
        if visited[index] {
            continue;
        }
        if paths.len() == limit {
            return Ok(PathSearchResult {
                paths,
                truncated: true,
            });
        }
        path.nodes.push(edge.node);
        path.kinds.push(edge.kind);
        if edge.node == target {
            paths.push(path.clone());
        } else if path.kinds.len() < max_depth {
            visited[index] = true;
            stack.push(
                neighbors(edge.node)
                    .map_err(TraversalError::Source)?
                    .into_iter(),
            );
            continue;
        }
        path.nodes.pop();
        path.kinds.pop();
    }
    Ok(PathSearchResult {
        paths,
        truncated: false,
    })
}

/// Weakly connected components of the selected nodes only. Supply outgoing
/// neighbors. Components and their members are ordered by ascending node ID.
pub fn connected_components<E, F>(
    node_count: u32,
    selected: &[NodeId],
    mut neighbors: F,
) -> Result<ConnectedComponents, TraversalError<E>>
where
    F: FnMut(NodeId) -> Result<Vec<NodeId>, E>,
{
    let mut selected = selected.to_vec();
    selected.sort_unstable();
    selected.dedup();
    let mut selected_mask = vec![false; node_count as usize];
    for &node in &selected {
        validate_node(node, node_count)?;
        selected_mask[node.0 as usize] = true;
    }
    let mut adjacency = vec![Vec::new(); node_count as usize];
    for &node in &selected {
        for adjacent in neighbors(node).map_err(TraversalError::Source)? {
            validate_node(adjacent, node_count)?;
            if selected_mask[adjacent.0 as usize] {
                adjacency[node.0 as usize].push(adjacent);
                adjacency[adjacent.0 as usize].push(node);
            }
        }
    }
    Ok(components_from_adjacency(&selected, &adjacency))
}

pub(crate) fn components_from_adjacency(
    selected: &[NodeId],
    adjacency: &[Vec<NodeId>],
) -> ConnectedComponents {
    let mut component_of = vec![None; adjacency.len()];
    let mut components = Vec::new();
    for start in selected {
        if component_of[start.0 as usize].is_some() {
            continue;
        }
        let index = components.len();
        let mut nodes = Vec::new();
        let mut queue = VecDeque::from([*start]);
        component_of[start.0 as usize] = Some(index);
        while let Some(node) = queue.pop_front() {
            nodes.push(node);
            for neighbor in &adjacency[node.0 as usize] {
                if component_of[neighbor.0 as usize].is_none() {
                    component_of[neighbor.0 as usize] = Some(index);
                    queue.push_back(*neighbor);
                }
            }
        }
        nodes.sort_unstable();
        components.push(nodes);
    }
    ConnectedComponents {
        components,
        component_of,
    }
}

fn validate_node<E>(node: NodeId, node_count: u32) -> Result<(), TraversalError<E>> {
    if node.0 < node_count {
        Ok(())
    } else {
        Err(TraversalError::InvalidNode { node, node_count })
    }
}

fn reconstruct_path(
    start: NodeId,
    target: NodeId,
    parent: &[Option<(NodeId, EdgeKind)>],
) -> GraphPath {
    let mut nodes = vec![target];
    let mut kinds = Vec::new();
    let mut current = target;
    while current != start {
        let (previous, kind) = parent[current.0 as usize].expect("target has a parent chain");
        nodes.push(previous);
        kinds.push(kind);
        current = previous;
    }
    nodes.reverse();
    kinds.reverse();
    GraphPath { nodes, kinds }
}
