use std::collections::BTreeMap;

use crate::model::{GraphData, TerritoryCluster};

const GOLDEN_ANGLE: f32 = 2.399_963_2;

/// Keep the resting view legible in two dimensions, with depth for orbit.
/// Larger directories anchor the center. Smaller ones occupy the nearest
/// free ring, leaving room between the nameplates.
pub fn compute_layout(graph: &mut GraphData) {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, node) in graph.nodes.iter_mut().enumerate() {
        groups.entry(node.cluster.clone()).or_default().push(i);
        node.degree = 0;
    }
    compute_degrees(graph);
    let mut ordered: Vec<_> = groups.values_mut().collect();
    ordered.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let mut circles = Vec::new();
    for members in ordered {
        members.sort_by_key(|&i| std::cmp::Reverse(graph.nodes[i].degree));
        let r = 13.0 * (members.len() as f32).sqrt() + 26.;
        let (x, y) = free_center(&circles, r);
        circles.push((x, y, r));
        let z = (circles.len() as f32 * GOLDEN_ANGLE).sin() * 20.;
        for (rank, &i) in members.iter().enumerate() {
            let a = rank as f32 * GOLDEN_ANGLE + 0.04 * (rank as f32 * 7.6).sin();
            let d = 13. * (rank as f32).sqrt() + 3. * (i as f32 * 17.).sin();
            let n = &mut graph.nodes[i];
            n.x = x + d * a.cos();
            n.y = y + d * a.sin();
            n.z = z + (a * 1.7).sin() * r * 0.32;
        }
    }
    if !circles.is_empty() {
        fit_layout(graph, &circles);
    }
    graph.territories = compute_territories(graph, &groups);
    graph
        .territories
        .sort_by_key(|t| std::cmp::Reverse(t.count));
}

fn free_center(circles: &[(f32, f32, f32)], r: f32) -> (f32, f32) {
    if circles.is_empty() {
        return (0., 0.);
    }
    // Each trial ring is a fixed 8 world units farther from the center.
    let mut ring = 1;
    loop {
        let distance = ring as f32 * 8.;
        for step in 0..48 {
            let a = step as f32 * std::f32::consts::TAU / 48. + 0.35;
            let (x, y) = (distance * a.cos(), distance * a.sin());
            if circles
                .iter()
                .all(|&(cx, cy, cr)| (x - cx).powi(2) + (y - cy).powi(2) >= (r + cr + 12.).powi(2))
            {
                return (x, y);
            }
        }
        ring += 1;
    }
}

fn fit_layout(graph: &mut GraphData, circles: &[(f32, f32, f32)]) {
    let (mut left, mut right, mut bottom, mut top) = (0f32, 0f32, 0f32, 0f32);
    for &(x, y, r) in circles {
        left = left.min(x - r);
        right = right.max(x + r);
        bottom = bottom.min(y - r);
        top = top.max(y + r);
    }
    let scale = (480. / (right - left).max(top - bottom)).min(2.);
    for n in &mut graph.nodes {
        n.x = (n.x - (left + right) * 0.5) * scale;
        n.y = (n.y - (bottom + top) * 0.5) * scale;
        n.z *= scale;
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
                + 6.0;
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
            end_line: Some(1),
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
