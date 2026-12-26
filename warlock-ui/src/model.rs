use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewTab {
    Graph,
    Territories,
    Symbols,
    Source,
    Pitlord,
    Archivist,
    Decisions,
    Status,
}

#[derive(Debug, Clone)]
pub struct GraphNode {
    pub id: String,
    pub node_id: Option<u64>,
    pub name: String,
    pub kind: String,
    pub language: String,
    pub path: String,
    pub line: Option<u64>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub degree: usize,
    pub cluster: String,
}

#[derive(Debug, Clone)]
pub struct GraphEdge {
    pub source: usize,
    pub target: usize,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct TerritoryCluster {
    pub name: String,
    pub cx: f32,
    pub cy: f32,
    pub cz: f32,
    pub radius: f32,
    pub count: usize,
    pub dominant_language: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayToggle {
    Orbit,
    Bloom,
    Territories,
    Edges,
    Labels,
    Isolate,
}

#[derive(Debug, Clone)]
pub struct DisplaySettings {
    pub auto_rotate: bool,
    pub show_bloom: bool,
    pub show_territories: bool,
    pub show_edges: bool,
    pub show_labels: bool,
    pub isolate_neighborhood: bool,
    pub language_filter: Option<String>,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            auto_rotate: true,
            show_bloom: true,
            show_territories: true,
            show_edges: true,
            show_labels: true,
            isolate_neighborhood: false,
            language_filter: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub territories: Vec<TerritoryCluster>,
    pub id_to_index: HashMap<String, usize>,
    pub languages: BTreeMap<String, usize>,
    pub total_nodes: usize,
    pub total_edges: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ImpactResult {
    pub seed_id: String,
    pub impacted_ids: HashSet<String>,
    pub impacted_items: Vec<ImpactItem>,
}

#[derive(Debug, Clone)]
pub struct ImpactItem {
    pub id: String,
    pub name: String,
    pub path: String,
    pub depth: u64,
}

#[derive(Debug, Clone)]
pub struct PitlordFinding {
    pub rule_id: String,
    pub severity: String,
    pub path: String,
    pub line: Option<u64>,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct ArchivistDiagnostic {
    pub code: String,
    pub severity: String,
    pub path: String,
    pub line: Option<u64>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct DoctorBinary {
    pub name: String,
    pub found: bool,
    pub version: Option<String>,
    pub matches_expected: bool,
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceSnapshot {
    pub graph: GraphData,
    pub findings: Vec<PitlordFinding>,
    pub docs: Vec<ArchivistDiagnostic>,
    pub binaries: Vec<DoctorBinary>,
    pub snapshot_id: Option<String>,
    pub snapshot_dir: Option<String>,
    pub warnings: Vec<String>,
}

pub const MAX_RENDER_NODES: usize = 600;

pub fn parse_graph_export(value: &Value) -> GraphData {
    let root = value.get("result").unwrap_or(value);
    let raw_nodes = root
        .get("nodes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let raw_edges = root
        .get("edges")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut data = GraphData {
        total_nodes: raw_nodes.len(),
        total_edges: raw_edges.len(),
        truncated: raw_nodes.len() > MAX_RENDER_NODES,
        ..Default::default()
    };

    // Prefer file/module/struct/class/function nodes when capping huge graphs.
    let mut ranked: Vec<(u8, &Value)> = raw_nodes
        .iter()
        .map(|node| (node_priority(str_field(node, "kind")), node))
        .collect();
    ranked.sort_by_key(|(priority, _)| *priority);

    for (_, node) in ranked.into_iter().take(MAX_RENDER_NODES) {
        let numeric_id = node.get("node_id").and_then(Value::as_u64);
        let id = node
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| numeric_id.map(|n| n.to_string()));
        let Some(id) = id else {
            continue;
        };
        let path = str_field(node, "path").to_owned();
        let name = non_empty(str_field(node, "name"))
            .or_else(|| non_empty(str_field(node, "qualified_name")))
            .or_else(|| path.rsplit('/').next())
            .unwrap_or(&id)
            .to_owned();
        let language = non_empty(str_field(node, "language"))
            .unwrap_or_else(|| infer_language(&path))
            .to_owned();
        *data.languages.entry(language.clone()).or_insert(0) += 1;
        let idx = data.nodes.len();
        data.id_to_index.insert(id.clone(), idx);
        if let Some(n) = numeric_id {
            data.id_to_index.insert(n.to_string(), idx);
        }
        let cluster = node_cluster(&path);
        data.nodes.push(GraphNode {
            id,
            node_id: numeric_id,
            name,
            kind: str_field(node, "kind").to_owned(),
            language,
            path,
            line: node.get("line").and_then(Value::as_u64),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            degree: 0,
            cluster,
        });
    }

    for edge in raw_edges {
        let src = edge
            .get("source")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                edge.get("source_node_id")
                    .and_then(Value::as_u64)
                    .map(|n| n.to_string())
            });
        let dst = edge
            .get("target")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                edge.get("target_node_id")
                    .and_then(Value::as_u64)
                    .map(|n| n.to_string())
            });
        let (Some(src), Some(dst)) = (src, dst) else {
            continue;
        };
        if let (Some(&source), Some(&target)) =
            (data.id_to_index.get(&src), data.id_to_index.get(&dst))
            && source != target
        {
            let kind = non_empty(str_field(edge, "relation"))
                .or_else(|| non_empty(str_field(edge, "kind")))
                .unwrap_or("depends")
                .to_owned();
            data.edges.push(GraphEdge {
                source,
                target,
                kind,
            });
        }
    }

    crate::layout::compute_layout(&mut data);
    data
}

pub fn parse_impact(seed_id: &str, value: &Value) -> ImpactResult {
    let root = value.get("result").unwrap_or(value);
    let items_arr = root
        .get("dependents")
        .or_else(|| root.get("impacted"))
        .or_else(|| root.get("nodes"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut result = ImpactResult {
        seed_id: seed_id.to_owned(),
        ..Default::default()
    };
    for item in items_arr {
        let node = item.get("node").unwrap_or(item);
        let id = node
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                node.get("node_id")
                    .and_then(Value::as_u64)
                    .map(|n| n.to_string())
            });
        let Some(id) = id else {
            continue;
        };
        if !result.impacted_ids.insert(id.clone()) {
            continue;
        }
        let path = str_field(node, "path").to_owned();
        let name = non_empty(str_field(node, "name"))
            .or_else(|| path.rsplit('/').next())
            .unwrap_or(&id)
            .to_owned();
        let depth = item
            .get("depth")
            .or_else(|| item.get("distance"))
            .and_then(Value::as_u64)
            .unwrap_or(1);
        result.impacted_items.push(ImpactItem {
            id,
            name,
            path,
            depth,
        });
    }
    result
        .impacted_items
        .sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| a.path.cmp(&b.path)));
    result
}

pub fn parse_pitlord_findings(value: &Value) -> Vec<PitlordFinding> {
    let list = value
        .get("findings")
        .or_else(|| value.get("diagnostics"))
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    list.iter()
        .map(|item| {
            let loc = item.get("location");
            let path = loc
                .and_then(|l| l.get("path"))
                .and_then(Value::as_str)
                .or_else(|| item.get("path").and_then(Value::as_str))
                .unwrap_or("")
                .to_owned();
            let line = loc
                .and_then(|l| l.get("start_line").or_else(|| l.get("line")))
                .and_then(Value::as_u64)
                .or_else(|| item.get("line").and_then(Value::as_u64));
            PitlordFinding {
                rule_id: non_empty(str_field(item, "rule_id"))
                    .or_else(|| non_empty(str_field(item, "detector")))
                    .unwrap_or("finding")
                    .to_owned(),
                severity: non_empty(str_field(item, "severity"))
                    .unwrap_or("warning")
                    .to_owned(),
                path,
                line,
                summary: non_empty(str_field(item, "summary"))
                    .or_else(|| non_empty(str_field(item, "message")))
                    .unwrap_or("")
                    .to_owned(),
            }
        })
        .collect()
}

pub fn parse_archivist_diagnostics(value: &Value) -> Vec<ArchivistDiagnostic> {
    let list = value
        .get("diagnostics")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    list.iter()
        .map(|item| ArchivistDiagnostic {
            code: non_empty(str_field(item, "code"))
                .or_else(|| non_empty(str_field(item, "rule")))
                .unwrap_or("doc")
                .to_owned(),
            severity: non_empty(str_field(item, "severity"))
                .unwrap_or("warning")
                .to_owned(),
            path: str_field(item, "path").to_owned(),
            line: item.get("line").and_then(Value::as_u64),
            message: str_field(item, "message").to_owned(),
        })
        .collect()
}

pub fn parse_doctor_binaries(value: &Value) -> Vec<DoctorBinary> {
    let list = value
        .get("binaries")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    list.iter()
        .map(|item| DoctorBinary {
            name: str_field(item, "name").to_owned(),
            found: item.get("found").and_then(Value::as_bool).unwrap_or(false),
            version: item
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_owned),
            matches_expected: item
                .get("matches_expected")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
        .collect()
}

pub fn node_cluster(path: &str) -> String {
    match path.split_once('/') {
        Some((head, _)) if !head.is_empty() => head.to_owned(),
        _ => "root".to_owned(),
    }
}

fn node_priority(kind: &str) -> u8 {
    match kind {
        "file" | "module" | "package" => 0,
        "struct" | "class" | "interface" | "trait" | "enum" => 1,
        "function" | "method" => 2,
        _ => 3,
    }
}

fn str_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn non_empty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

fn infer_language(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "rs" => "rust",
        "py" => "python",
        "ts" | "tsx" | "mts" | "cts" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "go" => "go",
        "blood" => "blood",
        "cs" => "csharp",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "rb" => "ruby",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_graph_export_and_computes_finite_positions() {
        let payload = json!({
            "nodes": [
                {"id": "n1", "name": "main.rs", "kind": "file", "path": "src/main.rs"},
                {"id": "n2", "name": "lib.rs", "kind": "file", "path": "src/lib.rs"}
            ],
            "edges": [
                {"source": "n1", "target": "n2", "kind": "imports"}
            ]
        });
        let graph = parse_graph_export(&payload);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.languages.get("rust"), Some(&2));
        for node in &graph.nodes {
            assert!(node.x.is_finite() && node.y.is_finite());
        }
    }

    #[test]
    fn parses_pitlord_and_archivist_payloads() {
        let pitlord = json!({
            "findings": [{
                "rule_id": "cyclomatic-complexity",
                "severity": "high",
                "location": {"path": "src/main.rs", "start_line": 42},
                "summary": "too complex"
            }]
        });
        let findings = parse_pitlord_findings(&pitlord);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].path, "src/main.rs");
        assert_eq!(findings[0].line, Some(42));

        let docs = json!({
            "diagnostics": [{
                "code": "broken-link",
                "severity": "error",
                "path": "README.md",
                "line": 10,
                "message": "missing target"
            }]
        });
        let diags = parse_archivist_diagnostics(&docs);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "broken-link");
    }

    #[test]
    fn parses_arcana_numeric_node_ids_and_impact() {
        let export = json!({
            "result": {
                "nodes": [
                    {"node_id": 1, "name": "app.ts", "kind": "file", "path": "src/app.ts"},
                    {"node_id": 2, "name": "util.ts", "kind": "file", "path": "src/util.ts"}
                ],
                "edges": [
                    {"source_node_id": 1, "target_node_id": 2, "relation": "imports"}
                ]
            }
        });
        let graph = parse_graph_export(&export);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].kind, "imports");
        assert_eq!(graph.nodes[0].node_id, Some(1));

        let impact_payload = json!({
            "result": {
                "impacted": [
                    {"depth": 1, "node": {"node_id": 1, "name": "app.ts", "path": "src/app.ts"}}
                ]
            }
        });
        let impact = parse_impact("2", &impact_payload);
        assert!(impact.impacted_ids.contains("1"));
        assert_eq!(impact.impacted_items.len(), 1);
        assert_eq!(impact.impacted_items[0].depth, 1);

        let doctor = json!({
            "binaries": [
                {"name": "warlock", "found": true, "version": "0.7.0", "matches_expected": true}
            ]
        });
        let bins = parse_doctor_binaries(&doctor);
        assert_eq!(bins.len(), 1);
        assert!(bins[0].found && bins[0].matches_expected);
    }
}

/// A bounded slice of a source file for the Explore pane.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub path: String,
    pub start_line: u64,
    pub lines: Vec<String>,
    pub focus_line: Option<u64>,
    pub total_lines: usize,
}

/// A discovered architecture decision record.
#[derive(Debug, Clone)]
pub struct AdrDocument {
    pub title: String,
    pub filename: String,
    pub content: String,
}

/// Directed breadth-first shortest path over `graph.edges` (`from` → `to`).
/// Returns the node chain including both endpoints, or `None` when
/// unreachable.
pub fn shortest_path(graph: &GraphData, from: usize, to: usize) -> Option<Vec<usize>> {
    let count = graph.nodes.len();
    if from >= count || to >= count {
        return None;
    }
    if from == to {
        return Some(vec![from]);
    }
    let mut prev = vec![usize::MAX; count];
    let mut queue = std::collections::VecDeque::from([from]);
    prev[from] = from;
    while let Some(node) = queue.pop_front() {
        for edge in &graph.edges {
            if edge.source != node || prev[edge.target] != usize::MAX {
                continue;
            }
            prev[edge.target] = node;
            if edge.target == to {
                let mut path = vec![to];
                let mut cur = to;
                while cur != from {
                    cur = prev[cur];
                    path.push(cur);
                }
                path.reverse();
                return Some(path);
            }
            queue.push_back(edge.target);
        }
    }
    None
}

#[cfg(test)]
mod shortest_path_tests {
    use super::*;
    use crate::model::{GraphEdge, GraphNode};

    fn node(id: usize) -> GraphNode {
        GraphNode {
            id: format!("n{id}"),
            node_id: Some(id as u64),
            name: format!("node{id}"),
            kind: "function".to_owned(),
            language: "rust".to_owned(),
            path: format!("dir/file{id}.rs"),
            line: Some(1),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            degree: 0,
            cluster: "dir".to_owned(),
        }
    }

    fn graph(edges: &[(usize, usize)]) -> GraphData {
        let mut g = GraphData::default();
        for i in 0..6 {
            g.nodes.push(node(i));
        }
        for (source, target) in edges {
            g.edges.push(GraphEdge {
                source: *source,
                target: *target,
                kind: "calls".to_owned(),
            });
        }
        g
    }

    #[test]
    fn shortest_path_finds_directed_chain() {
        let g = graph(&[(0, 1), (1, 2), (2, 3), (0, 4), (4, 3)]);
        // BFS picks the shorter 0 -> 4 -> 3 route over 0 -> 1 -> 2 -> 3.
        assert_eq!(shortest_path(&g, 0, 3), Some(vec![0, 4, 3]));
        assert_eq!(shortest_path(&g, 0, 0), Some(vec![0]));
        // Directed: no path backwards from 3 to 0.
        assert_eq!(shortest_path(&g, 3, 0), None);
        assert_eq!(shortest_path(&g, 5, 0), None);
        // Equal-length alternatives pick a deterministic BFS result.
        let g2 = graph(&[(0, 1), (0, 2), (1, 3), (2, 3)]);
        let path = shortest_path(&g2, 0, 3).unwrap();
        assert_eq!(path.len(), 3);
        assert_eq!(path[0], 0);
        assert_eq!(path[2], 3);
    }
}
