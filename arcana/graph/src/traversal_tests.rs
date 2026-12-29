use std::convert::Infallible;

use crate::storage::{InMemoryGraph, Neighbor};
use crate::traversal::{
    TraversalError, bfs_distances, bounded_simple_paths, connected_components, shortest_path,
};
use crate::{Edge, EdgeKind, GraphDataset, NodeId};

fn graph() -> InMemoryGraph {
    InMemoryGraph::new(&GraphDataset {
        node_count: 6,
        edges: vec![
            edge(0, 1, 1),
            edge(0, 2, 2),
            edge(1, 3, 1),
            edge(2, 3, 2),
            edge(3, 4, 3),
            edge(4, 1, 4),
        ],
    })
    .unwrap()
}

fn edge(source: u32, target: u32, kind: u16) -> Edge {
    Edge {
        source: NodeId(source),
        target: NodeId(target),
        kind: EdgeKind(kind),
    }
}

fn outgoing(
    graph: &InMemoryGraph,
    node: NodeId,
) -> Result<Vec<Neighbor>, crate::storage::QueryError> {
    graph.forward_neighbors(node).map(<[Neighbor]>::to_vec)
}

#[test]
fn bfs_and_shortest_path_preserve_directed_edge_kinds() {
    let graph = graph();
    let distances = bfs_distances(graph.node_count(), &[NodeId(0)], 8, |node| {
        outgoing(&graph, node)
    })
    .unwrap();
    assert_eq!(distances[4], Some(3));
    assert_eq!(distances[5], None);

    let path = shortest_path(graph.node_count(), NodeId(0), NodeId(4), 8, |node| {
        outgoing(&graph, node)
    })
    .unwrap()
    .unwrap();
    assert_eq!(path.nodes, vec![NodeId(0), NodeId(1), NodeId(3), NodeId(4)]);
    assert_eq!(path.kinds, vec![EdgeKind(1), EdgeKind(1), EdgeKind(3)]);
}

#[test]
fn bounded_paths_avoid_cycles_and_report_truncation() {
    let graph = graph();
    let result = bounded_simple_paths(graph.node_count(), NodeId(0), NodeId(3), 8, 1, |node| {
        outgoing(&graph, node)
    })
    .unwrap();
    assert_eq!(result.paths.len(), 1);
    assert!(result.truncated);
    assert_eq!(result.paths[0].nodes, vec![NodeId(0), NodeId(1), NodeId(3)]);
}

#[test]
fn connected_components_are_deterministic_and_undirected() {
    let graph = graph();
    let selected = [NodeId(0), NodeId(1), NodeId(2), NodeId(3), NodeId(5)];
    let result = connected_components(graph.node_count(), &selected, |node| {
        Ok::<_, Infallible>(
            graph
                .forward_neighbors(node)
                .unwrap()
                .iter()
                .map(|neighbor| neighbor.node)
                .collect(),
        )
    })
    .unwrap();
    assert_eq!(
        result.components,
        vec![
            vec![NodeId(0), NodeId(1), NodeId(2), NodeId(3)],
            vec![NodeId(5)]
        ]
    );
    assert_eq!(result.component_of[0], Some(0));
    assert_eq!(result.component_of[5], Some(1));
}

fn neighbors(node: NodeId) -> Result<Vec<Neighbor>, &'static str> {
    Ok(match node.0 {
        0 => vec![Neighbor {
            node: NodeId(1),
            kind: EdgeKind(10),
        }],
        1 => vec![Neighbor {
            node: NodeId(2),
            kind: EdgeKind(20),
        }],
        _ => Vec::new(),
    })
}

#[test]
fn shortest_path_returns_nodes_and_edge_kinds() {
    let path = shortest_path(3, NodeId(0), NodeId(2), 2, neighbors)
        .unwrap()
        .unwrap();
    assert_eq!(path.nodes, vec![NodeId(0), NodeId(1), NodeId(2)]);
    assert_eq!(path.kinds, vec![EdgeKind(10), EdgeKind(20)]);
}

#[test]
fn shortest_path_respects_depth_bound() {
    assert_eq!(
        shortest_path(3, NodeId(0), NodeId(2), 1, neighbors).unwrap(),
        None
    );
}

#[test]
fn shortest_path_rejects_invalid_nodes() {
    let error = shortest_path(3, NodeId(3), NodeId(2), 2, neighbors).unwrap_err();
    assert!(matches!(
        error,
        TraversalError::InvalidNode {
            node: NodeId(3),
            node_count: 3
        }
    ));
}

#[test]
fn multi_source_bfs_expands_each_interior_node_once() {
    let mut expanded = Vec::new();
    let distances = bfs_distances(4, &[NodeId(1), NodeId(0), NodeId(1)], 1, |node| {
        expanded.push(node);
        neighbors(node)
    })
    .unwrap();
    assert_eq!(expanded, [NodeId(1), NodeId(0)]);
    assert_eq!(distances, [Some(0), Some(0), Some(1), None]);
    assert_eq!(bfs_distances(2, &[], 10, neighbors).unwrap(), [None, None]);
    assert_eq!(
        bfs_distances(2, &[NodeId(1)], 0, neighbors).unwrap(),
        [None, Some(0)]
    );
}

#[test]
fn bounded_paths_keep_parallel_relationships_and_backtrack_around_cycles() {
    let graph = InMemoryGraph::new(&GraphDataset {
        node_count: 3,
        edges: vec![edge(0, 1, 1), edge(0, 1, 2), edge(1, 0, 3), edge(1, 2, 4)],
    })
    .unwrap();
    let search = |depth, limit| {
        bounded_simple_paths(3, NodeId(0), NodeId(2), depth, limit, |id| {
            outgoing(&graph, id)
        })
        .unwrap()
    };
    let all = search(4, 2);
    assert!(!all.truncated);
    assert_eq!(all.paths.len(), 2);
    assert_eq!(all.paths[0].kinds, [EdgeKind(1), EdgeKind(4)]);
    assert_eq!(all.paths[1].kinds, [EdgeKind(2), EdgeKind(4)]);
    assert!(search(1, 5).paths.is_empty());
    let none = search(4, 0);
    assert!(none.truncated && none.paths.is_empty());
    let identity = bounded_simple_paths(1, NodeId(0), NodeId(0), 0, 1, neighbors).unwrap();
    assert_eq!(identity.paths[0].nodes, [NodeId(0)]);
    assert!(identity.paths[0].kinds.is_empty());
    assert!(!identity.truncated);
}

#[test]
fn simple_paths_support_deep_chains_without_recursion() {
    const N: u32 = 20_000;
    let result = bounded_simple_paths(N, NodeId(0), NodeId(N - 1), usize::MAX, 1, |id| {
        Ok::<_, Infallible>(vec![Neighbor {
            node: NodeId(id.0 + 1),
            kind: EdgeKind(2),
        }])
    })
    .unwrap();
    assert_eq!(result.paths[0].nodes.len(), N as usize);
    assert!(!result.truncated);
}

#[test]
fn components_use_only_selected_nodes_and_accept_reverse_edges() {
    let mut visited = Vec::new();
    let result = connected_components(5, &[NodeId(3), NodeId(0), NodeId(3), NodeId(2)], |id| {
        visited.push(id);
        Ok::<_, Infallible>(match id.0 {
            3 => vec![NodeId(0), NodeId(0), NodeId(1)],
            2 => vec![NodeId(1), NodeId(2)],
            _ => vec![],
        })
    })
    .unwrap();
    assert_eq!(visited, [NodeId(0), NodeId(2), NodeId(3)]);
    assert_eq!(
        result.components,
        [vec![NodeId(0), NodeId(3)], vec![NodeId(2)]]
    );
    assert_eq!(result.component_of, [Some(0), None, Some(1), Some(0), None]);
}

#[test]
fn traversal_rejects_invalid_inputs_and_invalid_callback_results() {
    let bad = NodeId(1);
    let zero = NodeId(0);
    let adjacent = |_| Ok::<_, &'static str>(vec![bad]);
    for err in [
        bfs_distances(1, &[bad], 0, neighbors).unwrap_err(),
        bfs_distances(1, &[zero], 1, neighbors).unwrap_err(),
        bounded_simple_paths(1, zero, bad, 0, 0, neighbors).unwrap_err(),
        connected_components(1, &[bad], adjacent).unwrap_err(),
        connected_components(1, &[zero], adjacent).unwrap_err(),
    ] {
        assert!(matches!(err, TraversalError::InvalidNode {node, node_count: 1} if node == bad));
    }
    let err = bounded_simple_paths(2, NodeId(1), zero, 1, 1, neighbors).unwrap_err();
    assert!(matches!(
        err,
        TraversalError::InvalidNode {
            node: NodeId(2),
            node_count: 2
        }
    ));
}

#[test]
fn traversal_propagates_neighbor_errors() {
    let fail = |_| Err("unavailable");
    let start = NodeId(0);
    for err in [
        bfs_distances(2, &[start], 1, fail).unwrap_err(),
        bounded_simple_paths(2, start, NodeId(1), 1, 1, fail).unwrap_err(),
        connected_components(2, &[start], |_| Err("unavailable")).unwrap_err(),
    ] {
        assert!(matches!(err, TraversalError::Source("unavailable")));
    }
}
