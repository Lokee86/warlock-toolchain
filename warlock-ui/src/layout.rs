use crate::{catalog::Catalog, model::TerritoryCluster};
use std::collections::{BTreeMap, HashSet};

const GOLDEN_ANGLE: f32 = 2.399_963_2;

/// Every symbol receives a permanent 3D position. Low-discrepancy radii
/// spread even the first few visible members across the whole region.
pub fn compute_layout(graph: &mut Catalog, chosen: &HashSet<usize>) -> Vec<TerritoryCluster> {
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        groups.entry(node.cluster.clone()).or_default().push(i);
    }
    let mut ordered: Vec<_> = groups.into_iter().collect();
    ordered.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    let mut circles = Vec::new();
    let mut regions = Vec::new();
    for (name, mut members) in ordered {
        members.sort_by_key(|&i| {
            (
                !chosen.contains(&i),
                std::cmp::Reverse(graph.nodes[i].degree),
            )
        });
        let r = 10. * (members.len() as f32).powf(0.255) + 7.;
        let (x, y) = free_center(&circles, r);
        circles.push((x, y, r));
        let z = (circles.len() as f32 * GOLDEN_ANGLE).sin() * 22.;
        regions.push(TerritoryCluster {
            name,
            cx: x,
            cy: y,
            cz: z,
            radius: r,
            count: members.len(),
            dominant_language: dominant_language(graph, &members),
            overview: members.iter().take_while(|i| chosen.contains(i)).count(),
            members,
        });
    }
    if !circles.is_empty() {
        fit_layout(graph, &mut regions, &circles);
    }
    regions
}

fn place_stars(graph: &mut Catalog, t: &TerritoryCluster) {
    for (rank, &i) in t.members.iter().enumerate() {
        let a = rank as f32 * GOLDEN_ANGLE + 0.21 * (rank as f32 * 7.6).sin();
        let fraction = (rank as u32).reverse_bits() as f32 / u32::MAX as f32;
        let d = 0.92 * t.radius * fraction.sqrt();
        let n = &mut graph.nodes[i];
        n.x = t.cx + d * a.cos();
        n.y = t.cy + d * a.sin();
        n.z = t.cz + (a * 1.7).sin() * t.radius * 0.24;
    }
}

fn free_center(circles: &[(f32, f32, f32)], r: f32) -> (f32, f32) {
    if circles.is_empty() {
        return (0., 0.);
    }
    // Avoid a quadratic packing search on wide workspaces. The tail
    // occupies concentric rings outside the packed core.
    const CORE: usize = 96;
    if circles.len() >= CORE {
        let gap = circles[CORE - 1].2 * 2. + 12.;
        let mut radius = circles[..CORE]
            .iter()
            .map(|&(x, y, r)| x.hypot(y) + r)
            .fold(0f32, f32::max)
            + gap;
        let mut i = circles.len() - CORE;
        loop {
            let capacity = (std::f32::consts::PI / (gap / (radius * 2.)).asin()) as usize;
            if i < capacity {
                let a = std::f32::consts::TAU * i as f32 / capacity as f32;
                return (radius * a.cos(), radius * a.sin());
            }
            i -= capacity;
            radius += gap;
        }
    }
    // Each trial ring is a fixed 8 world units farther from the center.
    let mut ring = 1;
    loop {
        let distance = ring as f32 * 8.;
        for step in 0..48 {
            let a = step as f32 * std::f32::consts::TAU / 48. + 0.35;
            let (x, y) = (1.22 * distance * a.cos(), distance * a.sin());
            if circles
                .iter()
                .all(|&(cx, cy, cr)| (x - cx).powi(2) + (y - cy).powi(2) >= (r + cr + 27.).powi(2))
            {
                return (x, y);
            }
        }
        ring += 1;
    }
}

fn fit_layout(graph: &mut Catalog, regions: &mut [TerritoryCluster], circles: &[(f32, f32, f32)]) {
    let (mut left, mut right, mut bottom, mut top) = (0f32, 0f32, 0f32, 0f32);
    for &(x, y, r) in circles {
        left = left.min(x - r);
        right = right.max(x + r);
        bottom = bottom.min(y - r);
        top = top.max(y + r);
    }
    let scale = (535. / ((right - left) / 1.16).max(top - bottom)).min(2.);
    for t in regions {
        t.cx = (t.cx - (left + right) * 0.5) * scale;
        t.cy = (t.cy - (bottom + top) * 0.5) * scale;
        t.cz *= scale;
        t.radius *= scale;
        place_stars(graph, t);
    }
}

fn dominant_language(graph: &Catalog, members: &[usize]) -> String {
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
    use crate::model::{GraphData, GraphEdge, GraphNode};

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
        let mut graph = Catalog::default();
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
                graph.nodes[i].degree += 1;
                graph.nodes[i + 1].degree += 1;
                graph.edges.push(GraphEdge {
                    source: i,
                    target: i + 1,
                    kind: "calls".to_owned(),
                });
            }
        }
        let territories = compute_layout(&mut graph, &HashSet::new());
        GraphData {
            catalog: std::sync::Arc::new(graph),
            territories,
            ..Default::default()
        }
    }

    #[test]
    fn compute_layout_is_deterministic_for_identical_graphs() {
        let clusters = ["lexicon", "arcana", "pitlord", "root"];
        let a = sample_graph(100, &clusters, true);
        let b = sample_graph(100, &clusters, true);
        for (na, nb) in a.nodes.iter().zip(b.nodes.iter()) {
            assert_eq!(na.x.to_bits(), nb.x.to_bits());
            assert_eq!(na.y.to_bits(), nb.y.to_bits());
            assert_eq!(na.z.to_bits(), nb.z.to_bits());
        }
    }

    #[test]
    fn compute_layout_handles_empty_single_and_clustered_graphs() {
        let empty = GraphData::default();
        assert!(empty.territories.is_empty());

        let single = sample_graph(1, &["lexicon"], false);
        assert!(single.nodes[0].x.is_finite());
        assert!(single.nodes[0].y.is_finite());
        assert!(single.nodes[0].z.is_finite());
        assert_eq!(single.territories.len(), 1);
        assert_eq!(single.territories[0].name, "lexicon");
        assert_eq!(single.territories[0].count, 1);
        assert_eq!(single.territories[0].dominant_language, "rust");

        let clustered = sample_graph(100, &["lexicon", "arcana", "pitlord", "root"], true);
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
