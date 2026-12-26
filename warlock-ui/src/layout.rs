use std::collections::BTreeMap;
use std::f32::consts::TAU;

use crate::model::GraphData;

/// Deterministic directory-clustered initial placement followed by a bounded
/// force-directed relaxation pass so graphs open cleanly at 60fps with zero
/// random jitter between sessions.
pub fn compute_layout(graph: &mut GraphData) {
    let count = graph.nodes.len();
    if count == 0 {
        return;
    }

    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, node) in graph.nodes.iter().enumerate() {
        let cluster = node
            .path
            .split('/')
            .next()
            .filter(|part| !part.is_empty())
            .unwrap_or("root")
            .to_owned();
        groups.entry(cluster).or_default().push(idx);
    }

    let group_count = groups.len().max(1) as f32;
    let outer_radius = 160.0 + (count as f32).sqrt() * 28.0;
    for (group_index, (_, members)) in groups.into_iter().enumerate() {
        let angle = TAU * (group_index as f32) / group_count;
        let cx = outer_radius * angle.cos();
        let cy = outer_radius * angle.sin();
        let member_count = members.len().max(1) as f32;
        let inner_radius = 28.0 + member_count.sqrt() * 22.0;
        for (local_index, node_index) in members.into_iter().enumerate() {
            let sub_angle = TAU * (local_index as f32) / member_count;
            let ring = 0.45 + 0.55 * ((local_index % 3) as f32 / 2.0);
            graph.nodes[node_index].x = cx + inner_radius * ring * sub_angle.cos();
            graph.nodes[node_index].y = cy + inner_radius * ring * sub_angle.sin();
        }
    }

    relax_edges(graph, if count <= 250 { 32 } else { 14 });
}

fn relax_edges(graph: &mut GraphData, iterations: usize) {
    let count = graph.nodes.len();
    let mut disp_x = vec![0.0_f32; count];
    let mut disp_y = vec![0.0_f32; count];

    for step in 0..iterations {
        disp_x.fill(0.0);
        disp_y.fill(0.0);
        let cooling = 1.0 - (step as f32 / iterations as f32);

        // Short-range repulsion (sampled stride for larger graphs to stay <50ms).
        let stride = if count > 220 { 3 } else { 1 };
        for i in 0..count {
            let mut j = i + 1;
            while j < count {
                let dx = graph.nodes[i].x - graph.nodes[j].x;
                let dy = graph.nodes[i].y - graph.nodes[j].y;
                let dist_sq = (dx * dx + dy * dy).max(16.0);
                if dist_sq < 22_500.0 {
                    let force = 1_400.0 / dist_sq;
                    let dist = dist_sq.sqrt();
                    let fx = (dx / dist) * force;
                    let fy = (dy / dist) * force;
                    disp_x[i] += fx;
                    disp_y[i] += fy;
                    disp_x[j] -= fx;
                    disp_y[j] -= fy;
                }
                j += stride;
            }
        }

        // Spring attraction along graph edges.
        for edge in &graph.edges {
            let dx = graph.nodes[edge.target].x - graph.nodes[edge.source].x;
            let dy = graph.nodes[edge.target].y - graph.nodes[edge.source].y;
            let dist = (dx * dx + dy * dy).sqrt().max(1.0);
            let pull = (dist - 95.0) * 0.045;
            let fx = (dx / dist) * pull;
            let fy = (dy / dist) * pull;
            disp_x[edge.source] += fx;
            disp_y[edge.source] += fy;
            disp_x[edge.target] -= fx;
            disp_y[edge.target] -= fy;
        }

        let max_step = 28.0 * cooling.max(0.15);
        for i in 0..count {
            let mag = (disp_x[i] * disp_x[i] + disp_y[i] * disp_y[i]).sqrt();
            if mag > 0.01 {
                let scale = mag.min(max_step) / mag;
                graph.nodes[i].x += disp_x[i] * scale;
                graph.nodes[i].y += disp_y[i] * scale;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GraphEdge, GraphNode};

    fn sample_graph(paths: &[&str]) -> GraphData {
        let mut graph = GraphData::default();
        for (index, path) in paths.iter().enumerate() {
            graph.id_to_index.insert((*path).to_owned(), index);
            graph.nodes.push(GraphNode {
                id: (*path).to_owned(),
                node_id: Some(index as u64),
                name: path.rsplit('/').next().unwrap_or(path).to_owned(),
                kind: "file".to_owned(),
                language: "rust".to_owned(),
                path: (*path).to_owned(),
                line: None,
                x: 0.0,
                y: 0.0,
            });
        }
        graph.total_nodes = graph.nodes.len();
        for pair in graph.nodes.windows(2) {
            graph.edges.push(GraphEdge {
                source: graph.id_to_index[&pair[0].id],
                target: graph.id_to_index[&pair[1].id],
                kind: "imports".to_owned(),
            });
        }
        graph.total_edges = graph.edges.len();
        graph
    }

    fn positions(graph: &GraphData) -> Vec<(u32, u32)> {
        graph
            .nodes
            .iter()
            .map(|node| (node.x.to_bits(), node.y.to_bits()))
            .collect()
    }

    #[test]
    fn compute_layout_is_deterministic_for_identical_graphs() {
        let paths: Vec<String> = (0..100)
            .map(|i| format!("crate{}/mod{}/file{}.rs", i % 4, i % 7, i))
            .collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut first = sample_graph(&refs);
        let mut second = sample_graph(&refs);
        compute_layout(&mut first);
        compute_layout(&mut second);
        assert_eq!(positions(&first), positions(&second));
    }

    #[test]
    fn compute_layout_handles_empty_single_and_clustered_graphs() {
        let mut empty = GraphData::default();
        compute_layout(&mut empty);
        assert!(empty.nodes.is_empty());

        let mut single = sample_graph(&["src/main.rs"]);
        compute_layout(&mut single);
        assert!(single.nodes[0].x.is_finite() && single.nodes[0].y.is_finite());

        let paths: Vec<String> = (0..100)
            .map(|i| format!("crate{}/mod{}/file{}.rs", i % 4, i % 7, i))
            .collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut clustered = sample_graph(&refs);
        compute_layout(&mut clustered);
        for node in &clustered.nodes {
            assert!(node.x.is_finite() && node.y.is_finite(), "{}", node.path);
        }
    }
}
