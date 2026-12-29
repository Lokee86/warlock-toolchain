//! Decode the bounded Arcana export once. Sampling only determines which stars appear first.
use std::collections::{HashMap, HashSet};

use crate::model::{GraphData, GraphEdge, GraphNode, OVERVIEW_STARS, node_cluster, node_priority};
use crate::network::{component, contract};
use serde::Deserialize;

#[derive(Debug, Default)]
pub struct Catalog {
    pub nested: bool,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub ids: HashMap<String, usize>,
    pub paths: HashMap<String, usize>,
    pub kinds: std::collections::BTreeSet<String>,
    pub incoming: Vec<Vec<usize>>,
    pub outgoing: Vec<Vec<usize>>,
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
    language: Option<String>,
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
        let extension = std::path::Path::new(&self.path)
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default();
        let syntax = arcana::languages::source(extension, self.language.as_deref());
        Some(GraphNode {
            id,
            node_id: self.node_id,
            name,
            kind: self.kind,
            language: syntax.label.to_owned(),
            language_inferred: syntax.inferred,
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

pub fn parse_graph_export(value: serde_json::Value) -> Result<GraphData, String> {
    let response: Response =
        serde_json::from_value(value).map_err(|e| format!("Invalid graph: {e}"))?;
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
        c.paths.entry(n.path.clone()).or_insert(i);
        c.kinds.insert(n.kind.clone());
        c.nodes.push(n);
    }
    c.nested = crate::network::partition(&mut c.nodes);
    c.outgoing.resize_with(c.nodes.len(), Vec::new);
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
        c.outgoing[source].push(c.edges.len());
        c.incoming[target].push(c.edges.len());
        c.edges.push(GraphEdge {
            source,
            target,
            kind: e.relation,
        });
    }
    let total = export.count.unwrap_or(c.nodes.len());
    Ok(c.into_graph(total))
}

impl Catalog {
    // Keep endpoints together. Reserve part of the view for cross-component
    // edges and shared contracts, then fill in local call neighborhoods.
    fn selection(&self) -> HashSet<usize> {
        if self.nodes.len() <= OVERVIEW_STARS {
            return (0..self.nodes.len()).collect();
        }
        // Keep an anchor even in a quiet region. Weight local edge quotas
        // by sqrt(size) so one very large package cannot fill the sky.
        let mut regions = std::collections::BTreeMap::new();
        for (i, n) in self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| component(n) || contract(n))
        {
            let (size, best) = regions.entry(&n.cluster).or_insert((0usize, i));
            *size += 1;
            if n.degree > self.nodes[*best].degree {
                *best = i;
            }
        }
        let mut anchors: Vec<_> = regions.values().copied().collect();
        anchors.sort_by_key(|&(size, _)| std::cmp::Reverse(size));
        let mut chosen: HashSet<_> = anchors.into_iter().take(150).map(|(_, i)| i).collect();
        let mut ranked: Vec<_> = self
            .edges
            .iter()
            .filter(|e| {
                [e.source, e.target].into_iter().all(|i| {
                    let n = &self.nodes[i];
                    component(n) || contract(n)
                })
            })
            .collect();
        ranked.sort_by_cached_key(|e| {
            let (a, b) = (&self.nodes[e.source], &self.nodes[e.target]);
            (
                !contract(a) && !contract(b),
                !e.is_call(),
                node_priority(&a.kind),
            )
        });
        let mut visits = HashMap::new();
        ranked.sort_by_cached_key(|e| {
            let a = &self.nodes[e.source];
            let b = &self.nodes[e.target];
            let cross = a.cluster != b.cluster;
            let rank = visits.entry((cross, &a.cluster)).or_insert(0usize);
            *rank += 1;
            let weight = (regions[&a.cluster].0 as f32).sqrt();
            (
                !cross,
                !contract(a) && !contract(b),
                (*rank as f32 * 1000. / weight) as usize,
            )
        });
        let cross_limit = chosen.len() + 180;
        for e in ranked {
            if chosen.len() >= OVERVIEW_STARS {
                break;
            }
            let (a, b) = (&self.nodes[e.source], &self.nodes[e.target]);
            if a.cluster != b.cluster && chosen.len() >= cross_limit {
                continue;
            }
            if chosen.len()
                + usize::from(!chosen.contains(&e.source))
                + usize::from(!chosen.contains(&e.target))
                <= OVERVIEW_STARS
            {
                chosen.extend([e.source, e.target]);
            }
        }
        for i in 0..self.nodes.len() {
            if chosen.len() >= OVERVIEW_STARS {
                break;
            }
            chosen.insert(i);
        }
        chosen
    }

    fn into_graph(mut self, total_nodes: usize) -> GraphData {
        let chosen = self.selection();
        let mut data = GraphData {
            total_nodes,
            truncated: total_nodes > self.nodes.len(),
            territories: crate::layout::compute_layout(&mut self, &chosen),
            ..Default::default()
        };
        for n in &self.nodes {
            *data.languages.entry(n.language.clone()).or_default() += 1;
        }
        data.catalog = std::sync::Arc::new(self);
        data
    }
}
