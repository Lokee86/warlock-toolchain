use crate::{camera::FIT_DISTANCE, catalog::Catalog, model::TerritoryCluster};
use std::collections::{BTreeMap, HashSet};

const GOLDEN_ANGLE: f32 = 2.399_963_2;
pub const MAP_RADIUS: f32 = 264.;

/// Fit the entire volume, including the backs of the regions, inside
/// the camera's view at any orientation. Filters never move a symbol.
pub fn compute_layout(graph: &mut Catalog, chosen: &HashSet<usize>) -> Vec<TerritoryCluster> {
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (i, node) in graph.nodes.iter().enumerate() {
        groups.entry(node.cluster.clone()).or_default().push(i);
    }
    let mut ordered: Vec<_> = groups.into_iter().collect();
    ordered.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    let size = |n: usize| 10. * (n as f32).powf(0.255) + 7.;
    // Budget projected area so the home view has room for names and arrows.
    let area: f32 = ordered.iter().map(|(_, v)| size(v.len()).powi(2)).sum();
    let scale = (MAP_RADIUS * 0.69 / area.max(1.).sqrt()).min(2.6);
    let mut regions = Vec::with_capacity(ordered.len());
    let single = ordered.len() == 1;
    for (name, mut members) in ordered {
        members.sort_by_key(|&i| {
            (
                !chosen.contains(&i),
                std::cmp::Reverse(graph.nodes[i].degree),
            )
        });
        let radius = size(members.len()) * scale;
        let [cx, cy, cz] = if single {
            [0.; 3]
        } else {
            free_center(&regions, radius)
        };
        let region = TerritoryCluster {
            name,
            cx,
            cy,
            cz,
            radius,
            count: members.len(),
            dominant_language: dominant_language(graph, &members),
            overview: members.iter().take_while(|i| chosen.contains(i)).count(),
            members,
        };
        place_stars(graph, &region);
        regions.push(region);
    }
    regions
}

/// Low-discrepancy samples of a solid ball. Independent sequences control
/// enclosed volume, latitude and longitude, even for a small visible prefix.
fn in_ball(index: usize, radius: f32) -> [f32; 3] {
    let fraction = (index as u32).reverse_bits() as f32 / u32::MAX as f32;
    let distance = radius * fraction.cbrt();
    let mut n = index;
    let mut weight = 1. / 3.;
    let mut latitude = 0.;
    while n > 0 {
        latitude += (n % 3) as f32 * weight;
        weight /= 3.;
        n /= 3;
    }
    let z = 2. * latitude - 1.;
    let rho = distance * (1. - z * z).sqrt();
    let (sin, cos) = (index as f32 * GOLDEN_ANGLE).sin_cos();
    [rho * cos, rho * sin, distance * z]
}

fn place_stars(graph: &mut Catalog, t: &TerritoryCluster) {
    for (rank, &i) in t.members.iter().enumerate() {
        let [dx, dy, dz] = in_ball(rank, 0.92 * t.radius);
        let n = &mut graph.nodes[i];
        n.x = t.cx + dx;
        n.y = t.cy + dy;
        n.z = t.cz + dz;
    }
}

fn free_center(placed: &[TerritoryCluster], radius: f32) -> [f32; 3] {
    const CORE: usize = 96;
    const TRIALS: usize = 256;
    let extent = MAP_RADIUS - radius;
    if placed.is_empty() {
        return [0., 0., -extent * 0.41];
    }
    // Cap the packing work even for repositories with thousands of folders.
    if placed.len() >= CORE {
        return in_ball(placed.len() + CORE * TRIALS, extent);
    }
    let start = placed.len() * TRIALS;
    // Alternate near and far candidates so the largest groups also
    // separate in depth before the smaller regions fill the gaps.
    let depth = -0.76 * (placed.len() as f32 * GOLDEN_ANGLE + 0.4).cos();
    (start..start + TRIALS)
        .map(|i| in_ball(i, extent))
        .map(|p| {
            let score = placed
                .iter()
                .map(|t| clearance(p, radius, t))
                .fold(f32::INFINITY, f32::min);
            (
                p,
                score.min(2.1) / (1. + 2.4 * (p[2] / extent - depth).powi(2)),
            )
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0
}

/// Pack by 3D separation, also checking the projected footprints at Fit
/// and a quarter turn. The oblique views still allow genuine occlusion.
fn clearance([x, y, z]: [f32; 3], r: f32, t: &TerritoryCluster) -> f32 {
    let separation =
        ((x - t.cx).powi(2) + (y - t.cy).powi(2) + (z - t.cz).powi(2)) / (r + t.radius).powi(2);
    let footprint = |u: f32, depth: f32, v: f32, other_depth: f32| {
        let a = FIT_DISTANCE + other_depth;
        let b = FIT_DISTANCE + depth;
        ((u * a - v * b).powi(2) + (y * a - t.cy * b).powi(2))
            / ((r + 3.) * a + (t.radius + 3.) * b).powi(2)
    };
    let front = footprint(x, z, t.cx, t.cz);
    let side = footprint(z, x, t.cz, t.cx);
    (separation * 0.56).min(front).min(side * 2.4)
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
            language_inferred: false,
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
    fn regions_and_stars_fill_three_axes_and_fit_at_right_angles() {
        use crate::camera::Camera3D;
        use iced::{Rectangle, Size};
        let names: Vec<_> = (0..38).map(|i| format!("region{i}")).collect();
        let paths: Vec<_> = names.iter().map(String::as_str).collect();
        let graph = sample_graph(3800, &paths, true);
        let span = |values: Vec<f32>| {
            let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let min = values.iter().copied().fold(f32::INFINITY, f32::min);
            max - min
        };
        let b = Rectangle::with_size(Size::new(600., 600.));
        for (yaw, pitch) in [
            (0., 0.),
            (std::f32::consts::FRAC_PI_2, 0.),
            (0., 1.45),
            (2.4, 0.9),
        ] {
            let camera = Camera3D {
                yaw,
                pitch,
                ..Camera3D::default()
            };
            let mut xs = vec![];
            let mut ys = vec![];
            for t in &graph.territories {
                let p = camera.project(t.cx, t.cy, t.cz, b).unwrap();
                xs.push(p.screen.x);
                ys.push(p.screen.y);
                let mut depths = vec![];
                for &i in &t.members {
                    let n = &graph.nodes[i];
                    let star = camera.project(n.x, n.y, n.z, b).unwrap();
                    assert!(b.contains(star.screen));
                    depths.push(star.depth);
                }
                assert!(span(depths) > t.radius * 1.4);
            }
            assert!(span(xs) > b.width * 0.45 && span(ys) > b.height * 0.45);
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
