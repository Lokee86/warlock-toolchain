//! Decode the bounded Arcana export once. Only the constellation is sampled.
use std::collections::{HashMap, HashSet};

use crate::model::{
    GraphData, GraphEdge, GraphNode, MAX_RENDER_NODES, infer_language, node_cluster, node_priority,
};
use serde::Deserialize;

#[derive(Debug, Default)]
pub struct Catalog {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub ids: HashMap<String, usize>,
    pub incoming: Vec<Vec<usize>>,
}

#[derive(Deserialize)]
struct Response {
    ok: bool,
    result: Option<Export>,
    error: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct Export {
    count: Option<usize>,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Node {
    id: Option<String>,
    node_id: Option<u64>,
    name: String,
    qualified_name: String,
    kind: String,
    path: String,
    span: Option<Span>,
    line: Option<u64>,
    language: String,
}
#[derive(Deserialize)]
struct Span {
    start_line: Option<u64>,
    end_line: Option<u64>,
}
#[derive(Deserialize)]
struct Edge {
    source: Option<String>,
    target: Option<String>,
    source_node_id: Option<u64>,
    target_node_id: Option<u64>,
    #[serde(alias = "kind")]
    relation: String,
}

impl Node {
    fn into_node(self) -> Option<GraphNode> {
        let id = self.id.or_else(|| self.node_id.map(|n| n.to_string()))?;
        let name = [
            self.name.as_str(),
            self.qualified_name.as_str(),
            self.path.rsplit('/').next().unwrap_or(""),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or(&id)
        .to_owned();
        let language = if self.language.is_empty() {
            infer_language(&self.path).to_owned()
        } else {
            self.language
        };
        Some(GraphNode {
            id,
            node_id: self.node_id,
            name,
            kind: self.kind,
            language,
            cluster: node_cluster(&self.path),
            path: self.path,
            end_line: self.span.as_ref().and_then(|s| s.end_line),
            line: self.span.and_then(|s| s.start_line).or(self.line),
            x: 0.,
            y: 0.,
            z: 0.,
            degree: 0,
        })
    }
}

pub fn parse_graph_export(bytes: &[u8]) -> Result<GraphData, String> {
    let response: Response =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid graph: {e}"))?;
    if !response.ok {
        return Err(response
            .error
            .and_then(|e| e["message"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "Graph export failed".into()));
    }
    let export = response.result.ok_or("Missing graph result")?;
    let mut c = Catalog::default();
    for n in export.nodes.into_iter().filter_map(Node::into_node) {
        let i = c.nodes.len();
        if let Some(id) = n.node_id {
            c.ids.insert(id.to_string(), i);
        }
        c.ids.insert(n.id.clone(), i);
        c.nodes.push(n);
    }
    c.incoming.resize_with(c.nodes.len(), Vec::new);
    for e in export.edges {
        let lookup = |id: Option<String>, num: Option<u64>| {
            let key = num.map(|n| n.to_string()).or(id)?;
            c.ids.get(&key).copied()
        };
        let (Some(source), Some(target)) = (
            lookup(e.source, e.source_node_id),
            lookup(e.target, e.target_node_id),
        ) else {
            continue;
        };
        if source == target {
            continue;
        }
        c.nodes[source].degree += 1;
        c.nodes[target].degree += 1;
        c.incoming[target].push(c.edges.len());
        c.edges.push(GraphEdge {
            source,
            target,
            kind: e.relation,
        });
    }
    let total = export.count.unwrap_or(c.nodes.len());
    Ok(c.sample(total))
}

impl Catalog {
    // Keep endpoints together. Reserve part of the view for cross-component
    // edges and shared contracts, then fill in local call neighborhoods.
    fn selection(&self) -> HashSet<usize> {
        if self.nodes.len() <= MAX_RENDER_NODES {
            return (0..self.nodes.len()).collect();
        }
        let mut chosen = HashSet::new();
        let mut ranked: Vec<_> = self
            .edges
            .iter()
            .filter(|e| {
                let (a, b) = (&self.nodes[e.source], &self.nodes[e.target]);
                let external = |n: &GraphNode| {
                    (n.path.starts_with('@') && n.cluster != "@interstack") || n.path == "external"
                };
                !external(a) && !external(b)
            })
            .collect();
        ranked.sort_by_cached_key(|e| {
            let (a, b) = (&self.nodes[e.source], &self.nodes[e.target]);
            let rank = if a.cluster == "@interstack" || b.cluster == "@interstack" {
                0
            } else if a.cluster != b.cluster && (e.is_call() || e.kind == "imports") {
                1
            } else if e.is_call() {
                2
            } else {
                3
            };
            (rank, node_priority(&a.kind))
        });
        for e in ranked {
            if chosen.len() >= MAX_RENDER_NODES {
                break;
            }
            let (a, b) = (&self.nodes[e.source], &self.nodes[e.target]);
            if a.cluster != b.cluster && chosen.len() >= 180 {
                continue;
            }
            if chosen.len()
                + usize::from(!chosen.contains(&e.source))
                + usize::from(!chosen.contains(&e.target))
                <= MAX_RENDER_NODES
            {
                chosen.extend([e.source, e.target]);
            }
        }
        for i in 0..self.nodes.len() {
            if chosen.len() >= MAX_RENDER_NODES {
                break;
            }
            chosen.insert(i);
        }
        chosen
    }

    fn sample(self, total_nodes: usize) -> GraphData {
        let chosen = self.selection();
        let mut data = GraphData {
            total_nodes,
            truncated: total_nodes > chosen.len(),
            ..Default::default()
        };
        let mut indices = HashMap::new();
        for (i, n) in self
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| chosen.contains(i))
        {
            indices.insert(i, data.nodes.len());
            data.id_to_index.insert(n.id.clone(), data.nodes.len());
            *data.languages.entry(n.language.clone()).or_default() += 1;
            data.nodes.push(n.clone());
        }
        for e in &self.edges {
            if let (Some(&source), Some(&target)) = (indices.get(&e.source), indices.get(&e.target))
            {
                data.edges.push(GraphEdge {
                    source,
                    target,
                    kind: e.kind.clone(),
                });
            }
        }
        data.catalog = std::sync::Arc::new(self);
        crate::layout::compute_layout(&mut data);
        data
    }
}
