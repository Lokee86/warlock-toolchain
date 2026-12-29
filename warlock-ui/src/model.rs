use std::collections::{BTreeMap, HashSet};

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
    pub language_inferred: bool,
    pub path: String,
    pub line: Option<u64>,
    pub end_line: Option<u64>,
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
    pub members: Vec<usize>,
    pub overview: usize,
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
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            auto_rotate: false,
            show_bloom: true,
            show_territories: true,
            show_edges: true,
            show_labels: true,
            isolate_neighborhood: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GraphData {
    pub territories: Vec<TerritoryCluster>,
    pub languages: BTreeMap<String, usize>,
    pub catalog: std::sync::Arc<crate::catalog::Catalog>,
    pub total_nodes: usize,
    pub truncated: bool,
}

// Drawing and inspection share a single index space. Zooming or filtering
// cannot invalidate an ID stored in history, a traced path or an async result.
impl std::ops::Deref for GraphData {
    type Target = crate::catalog::Catalog;
    fn deref(&self) -> &Self::Target {
        &self.catalog
    }
}

#[derive(Debug, Clone, Default)]
pub struct ImpactResult {
    pub impacted_ids: HashSet<String>,
    pub impacted_items: Vec<ImpactItem>,
    pub total: usize,
}

#[derive(Debug, Clone)]
pub struct ImpactItem {
    pub id: String,
    pub name: String,
    pub path: String,
    pub depth: u64,
    pub line: Option<u64>,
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
    pub needs_init: bool,
    pub graph: GraphData,
    pub findings: Vec<PitlordFinding>,
    pub docs: Vec<ArchivistDiagnostic>,
    pub binaries: Vec<DoctorBinary>,
    pub publication: Option<std::sync::Arc<arcana::publication::Pin>>,
    pub observed_mtime: Option<std::time::SystemTime>,
    pub warnings: Vec<String>,
    pub docs_error: Option<String>,
    pub findings_error: Option<String>,
    pub adrs: Vec<AdrDocument>,
}

pub const OVERVIEW_STARS: usize = 600;

pub use crate::catalog::parse_graph_export;

#[cfg(test)]
pub fn test_graph(value: &Value) -> GraphData {
    let root = value.get("result").unwrap_or(value);
    let mut root = root.clone();
    if root.get("edges").is_none() {
        root["edges"] = serde_json::json!([]);
    }
    parse_graph_export(serde_json::json!({"ok":true,"result":root})).unwrap()
}

pub fn parse_impact(value: &Value) -> ImpactResult {
    let root = value.get("result").unwrap_or(value);
    let items_arr = root
        .get("dependents")
        .or_else(|| root.get("impacted"))
        .or_else(|| root.get("nodes"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut result = ImpactResult::default();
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
            line: node.pointer("/span/start_line").and_then(Value::as_u64),
        });
    }
    result.total = root
        .get("count")
        .and_then(Value::as_u64)
        .map_or(result.impacted_items.len(), |n| n as usize);
    result
        .impacted_items
        .sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| a.path.cmp(&b.path)));
    result
}

fn finding_summary(item: &Value) -> String {
    let summary =
        non_empty(str_field(item, "summary")).unwrap_or_else(|| str_field(item, "message"));
    let direct = item["evidence"]
        .as_array()
        .and_then(|items| items.iter().find(|e| e["kind"] == "direct-fan-in"))
        .and_then(|e| e["message"].as_str());
    match direct {
        Some(detail) => format!("{summary} · {detail}"),
        None => summary.to_owned(),
    }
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
            // Architecture detectors attach the path to a file scope.
            // Line-based findings have a more specific location instead.
            let path = [
                item.pointer("/location/path"),
                item.get("path"),
                item.pointer("/scope/path"),
            ]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|p| !p.is_empty())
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
                summary: finding_summary(item),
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

impl GraphEdge {
    pub fn is_call(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "calls"
                | "observed-calls"
                | "possible-calls"
                | "calls-endpoint"
                | "handled-by"
                | "publishes"
                | "consumes"
                | "invokes-process"
                | "produces-message"
                | "consumes-message"
        )
    }
}

pub fn node_cluster(path: &str) -> String {
    match path.split_once('/') {
        Some((head, _)) if !head.is_empty() => head.to_owned(),
        _ => "root".to_owned(),
    }
}

pub fn node_priority(kind: &str) -> u8 {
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

impl GraphNode {
    pub fn language_label(&self) -> std::borrow::Cow<'_, str> {
        if self.language_inferred && self.language != "unknown" {
            format!("{} (inferred)", self.language).into()
        } else {
            self.language.as_str().into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn catalog_distinguishes_recorded_inferred_and_unknown_languages() {
        let graph = test_graph(&json!({
            "nodes":[
                {"id":"a","kind":"file","path":"lib.h","language":"cpp"},
                {"id":"b","kind":"file","path":"lib.rb","language":null},
                {"id":"c","kind":"file","path":"index.svelte","language":"typescript"},
                {"id":"d","kind":"file","path":"noextension"}
            ],
            "edges":[]
        }));
        let language = |id: &str| graph.nodes[graph.ids[id]].language_label().into_owned();
        assert_eq!(language("a"), "cpp");
        assert_eq!(language("b"), "ruby (inferred)");
        assert_eq!(language("c"), "svelte (inferred)");
        assert_eq!(language("d"), "unknown");
    }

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
        let graph = test_graph(&payload);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.languages.get("rust"), Some(&2));
        for node in &graph.nodes {
            assert!(node.x.is_finite() && node.y.is_finite());
        }
    }

    #[test]
    fn file_scoped_pitlord_findings_reach_only_the_matching_overlay() {
        use crate::network::{Lens, Overlay, architecture};
        let graph = test_graph(&json!({"nodes":[
          {"node_id":1,"path":"api/model.rs"},{"node_id":2,"path":"app/main.rs"}
        ]}));
        let issues = parse_pitlord_findings(&json!({"findings":[
            {"detector":"impact-blast-radius","scope":{"kind":"file","path":"api/model.rs"},
             "summary":"Broad exposure","evidence":[{"kind":"direct-fan-in","message":"60 direct dependents"}]},
            {"rule_id":"dependency-pressure","scope":{"kind":"file","path":"api/model.rs"}},
            {"rule_id":"cyclomatic-complexity","scope":{"path":"api/model.rs"},"location":{"path":"app/main.rs","start_line":3}}
        ]}));
        assert!(issues[0].summary.contains("60 direct dependents"));
        assert_eq!(issues[2].path, "app/main.rs");
        let mut g = architecture(&graph.catalog, Lens::Dependencies);
        g.mark(&graph.catalog, &issues, Overlay::Findings);
        assert_eq!(g.blocks[0].findings, [0, 1]);
        assert_eq!(g.blocks[1].findings, [2]);
        g.mark(&graph.catalog, &issues, Overlay::Blast);
        assert_eq!(g.blocks[0].findings, [0]);
        assert!(g.blocks[1].findings.is_empty());
        g.mark(&graph.catalog, &issues, Overlay::Off);
        assert!(g.blocks[0].findings.is_empty());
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
    fn map_keeps_links_and_source_spans_when_sampling_large_exports() {
        let nodes: Vec<_> = (0..=OVERVIEW_STARS)
            .map(|id| json!({"node_id": id, "name": "test", "path": "a.rs", "span": {"start_line": 353}}))
            .collect();
        let graph = test_graph(&json!({"result": {
            "count": 90123,
            "nodes": nodes,
            "edges": [{"source_node_id": 0, "target_node_id": OVERVIEW_STARS, "relation": "calls"}]
        }}));
        assert!(graph.truncated);
        assert_eq!(graph.total_nodes, 90123);
        assert_eq!(graph.nodes.len(), OVERVIEW_STARS + 1);
        assert_eq!(graph.territories[0].overview, OVERVIEW_STARS);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.nodes[graph.edges[0].target].line, Some(353));

        let impact = parse_impact(&json!({"result": {
            "count": 31,
            "dependents": [{"node": nodes[0], "depth": 3}]
        }}));
        assert_eq!(impact.total, 31);
        assert_eq!(impact.impacted_items[0].line, Some(353));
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
        let graph = test_graph(&export);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].kind, "imports");
        assert_eq!(shortest_path(&graph, 0, 1), None);
        assert_eq!(graph.nodes[0].node_id, Some(1));

        let impact_payload = json!({
            "result": {
                "impacted": [
                    {"depth": 1, "node": {"node_id": 1, "name": "app.ts", "path": "src/app.ts"}}
                ]
            }
        });
        let impact = parse_impact(&impact_payload);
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

/// Directed breadth-first shortest call path over the displayed page (`from` → `to`).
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
        for &id in &graph.outgoing[node] {
            let edge = &graph.edges[id];
            if !edge.is_call() || prev[edge.target] != usize::MAX {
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
            language_inferred: false,
            path: format!("dir/file{id}.rs"),
            line: Some(1),
            end_line: Some(1),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            degree: 0,
            cluster: "dir".to_owned(),
        }
    }

    fn graph(edges: &[(usize, usize)]) -> GraphData {
        let mut g = crate::catalog::Catalog::default();
        g.outgoing.resize_with(6, Vec::new);
        for i in 0..6 {
            g.nodes.push(node(i));
        }
        for (source, target) in edges {
            g.outgoing[*source].push(g.edges.len());
            g.edges.push(GraphEdge {
                source: *source,
                target: *target,
                kind: "calls".to_owned(),
            });
        }
        GraphData {
            catalog: std::sync::Arc::new(g),
            ..Default::default()
        }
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
