use std::collections::BTreeMap;

use crate::model::{GraphData, TerritoryCluster};

const GOLDEN_ANGLE: f32 = 2.399_963_2;

/// Deterministic 3D territory-cluster layout.
///
/// Territory centers are distributed on an outer 3D Fibonacci sphere; each
/// cluster's member nodes are placed on concentric Fibonacci sub-spheres
/// around their center, then relaxed by a bounded 3D force pass (short-range
/// repulsion + spring attraction along edges). `degree` and the final
/// `territories` bounding spheres are computed from the relaxed positions.
pub fn compute_layout(graph: &mut GraphData) {
    let count = graph.nodes.len();
    if count == 0 {
        graph.territories.clear();
        return;
    }
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, node) in graph.nodes.iter().enumerate() {
        groups.entry(node.cluster.clone()).or_default().push(index);
    }
    let outer_radius = 180.0 + (count as f32).sqrt() * 24.0;
    for (group_index, (_name, members)) in groups.iter().enumerate() {
        let (cx, cy, cz) = fibonacci_dir(group_index, groups.len());
        place_cluster(
            graph,
            members,
            (cx * outer_radius, cy * outer_radius, cz * outer_radius),
        );
    }
    compute_degrees(graph);
    relax_edges(graph);
    graph.territories = compute_territories(graph, &groups);
}

/// Even point on a unit Fibonacci sphere for `index` of `total` points.
fn fibonacci_dir(index: usize, total: usize) -> (f32, f32, f32) {
    let total = total.max(1) as f32;
    let y = 1.0 - 2.0 * (index as f32 + 0.5) / total;
    let r = (1.0 - y * y).sqrt();
    let theta = GOLDEN_ANGLE * index as f32;
    (r * theta.cos(), y, r * theta.sin())
}

fn place_cluster(graph: &mut GraphData, members: &[usize], center: (f32, f32, f32)) {
    let inner_radius = 30.0 + (members.len() as f32).sqrt() * 20.0;
    for (local_index, &node_index) in members.iter().enumerate() {
        let (dx, dy, dz) = fibonacci_dir(local_index, members.len());
        let ring = 0.45 + 0.55 * ((local_index % 3) as f32 / 2.0);
        let node = &mut graph.nodes[node_index];
        node.x = center.0 + inner_radius * ring * dx;
        node.y = center.1 + inner_radius * ring * dy;
        node.z = center.2 + inner_radius * ring * dz;
    }
}

fn compute_degrees(graph: &mut GraphData) {
    for edge in &graph.edges {
        if edge.source < graph.nodes.len() {
            graph.nodes[edge.source].degree += 1;
        }
        if edge.target < graph.nodes.len() {
            graph.nodes[edge.target].degree += 1;
        }
    }
}

fn relax_edges(graph: &mut GraphData) {
    let count = graph.nodes.len();
    if count < 2 {
        return;
    }
    let repulsion = 160.0 / (count as f32).sqrt();
    let spring = 0.015;
    for _round in 0..3 {
        let mut dx = vec![0.0f32; count];
        let mut dy = vec![0.0f32; count];
        let mut dz = vec![0.0f32; count];
        for i in 0..count {
            for j in (i + 1)..count {
                let (ax, ay, az) = node_pos(graph, i);
                let (bx, by, bz) = node_pos(graph, j);
                let mut ddx = ax - bx;
                let mut ddy = ay - by;
                let mut ddz = az - bz;
                let dist = (ddx * ddx + ddy * ddy + ddz * ddz).sqrt().max(6.0);
                if dist > 140.0 {
                    continue;
                }
                let force = repulsion / (dist * dist);
                ddx /= dist;
                ddy /= dist;
                ddz /= dist;
                dx[i] += ddx * force;
                dy[i] += ddy * force;
                dz[i] += ddz * force;
                dx[j] -= ddx * force;
                dy[j] -= ddy * force;
                dz[j] -= ddz * force;
            }
        }
        for edge in &graph.edges {
            let (ax, ay, az) = node_pos(graph, edge.source);
            let (bx, by, bz) = node_pos(graph, edge.target);
            let ddx = bx - ax;
            let ddy = by - ay;
            let ddz = bz - az;
            dx[edge.source] += ddx * spring;
            dy[edge.source] += ddy * spring;
            dz[edge.source] += ddz * spring;
            dx[edge.target] -= ddx * spring;
            dy[edge.target] -= ddy * spring;
            dz[edge.target] -= ddz * spring;
        }
        for i in 0..count {
            let node = &mut graph.nodes[i];
            node.x += dx[i].clamp(-18.0, 18.0);
            node.y += dy[i].clamp(-18.0, 18.0);
            node.z += dz[i].clamp(-18.0, 18.0);
        }
    }
}

fn node_pos(graph: &GraphData, index: usize) -> (f32, f32, f32) {
    let node = &graph.nodes[index];
    (node.x, node.y, node.z)
}

fn compute_territories(
    graph: &GraphData,
    groups: &BTreeMap<String, Vec<usize>>,
) -> Vec<TerritoryCluster> {
    groups
        .iter()
        .map(|(name, members)| {
            let (cx, cy, cz) = centroid(graph, members);
            let radius = members
                .iter()
                .map(|&i| {
                    let (x, y, z) = node_pos(graph, i);
                    ((x - cx).powi(2) + (y - cy).powi(2) + (z - cz).powi(2)).sqrt()
                })
                .fold(0.0f32, f32::max)
                + 24.0;
            TerritoryCluster {
                name: name.clone(),
                cx,
                cy,
                cz,
                radius,
                count: members.len(),
                dominant_language: dominant_language(graph, members),
            }
        })
        .collect()
}

fn centroid(graph: &GraphData, members: &[usize]) -> (f32, f32, f32) {
    let n = members.len().max(1) as f32;
    let (sx, sy, sz) = members
        .iter()
        .map(|&i| node_pos(graph, i))
        .fold((0.0, 0.0, 0.0), |(ax, ay, az), (x, y, z)| {
            (ax + x, ay + y, az + z)
        });
    (sx / n, sy / n, sz / n)
}

fn dominant_language(graph: &GraphData, members: &[usize]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for &i in members {
        *counts.entry(graph.nodes[i].language.as_str()).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(language, _)| language.to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GraphEdge, GraphNode};

    fn node(id: usize, path: &str) -> GraphNode {
        GraphNode {
            id: format!("n{id}"),
            node_id: Some(id as u64),
            name: format!("node{id}"),
            kind: "function".to_owned(),
            language: "rust".to_owned(),
            path: path.to_owned(),
            line: Some(1),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            degree: 0,
            cluster: crate::model::node_cluster(path),
        }
    }

    fn sample_graph(count: usize, clusters: &[&str], with_edges: bool) -> GraphData {
        let mut graph = GraphData::default();
        for i in 0..count {
            let cluster = clusters[i % clusters.len()];
            let path = if cluster == "root" {
                format!("file{i}.rs")
            } else {
                format!("{cluster}/file{i}.rs")
            };
            graph.nodes.push(node(i, &path));
        }
        if with_edges {
            for i in 0..count.saturating_sub(1) {
                graph.edges.push(GraphEdge {
                    source: i,
                    target: i + 1,
                    kind: "calls".to_owned(),
                });
            }
        }
        graph
    }

    #[test]
    fn compute_layout_is_deterministic_for_identical_graphs() {
        let clusters = ["lexicon", "arcana", "pitlord", "root"];
        let mut a = sample_graph(100, &clusters, true);
        let mut b = sample_graph(100, &clusters, true);
        compute_layout(&mut a);
        compute_layout(&mut b);
        for (na, nb) in a.nodes.iter().zip(b.nodes.iter()) {
            assert_eq!(na.x.to_bits(), nb.x.to_bits());
            assert_eq!(na.y.to_bits(), nb.y.to_bits());
            assert_eq!(na.z.to_bits(), nb.z.to_bits());
        }
    }

    #[test]
    fn compute_layout_handles_empty_single_and_clustered_graphs() {
        let mut empty = GraphData::default();
        compute_layout(&mut empty);
        assert!(empty.territories.is_empty());

        let mut single = sample_graph(1, &["lexicon"], false);
        compute_layout(&mut single);
        assert!(single.nodes[0].x.is_finite());
        assert!(single.nodes[0].y.is_finite());
        assert!(single.nodes[0].z.is_finite());
        assert_eq!(single.territories.len(), 1);
        assert_eq!(single.territories[0].name, "lexicon");
        assert_eq!(single.territories[0].count, 1);
        assert_eq!(single.territories[0].dominant_language, "rust");

        let mut clustered = sample_graph(100, &["lexicon", "arcana", "pitlord", "root"], true);
        compute_layout(&mut clustered);
        assert!(
            clustered
                .nodes
                .iter()
                .all(|n| n.x.is_finite() && n.y.is_finite() && n.z.is_finite())
        );
        assert_eq!(clustered.territories.len(), 4);
        assert!(
            clustered
                .territories
                .iter()
                .all(|t| t.radius.is_finite() && t.radius > 0.0)
        );
        assert_eq!(clustered.nodes[0].degree, 1);
        assert_eq!(clustered.nodes[1].degree, 2);
    }
}
