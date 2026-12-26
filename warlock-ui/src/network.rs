//! Directed architecture and change-impact views over indexed Arcana edges.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::model::{GraphEdge, GraphNode, PitlordFinding};
use crate::{
    catalog::Catalog,
    usage::{Evidence, Usage},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lens {
    #[default]
    Dependencies,
    Calls,
    Interstack,
}
impl std::fmt::Display for Lens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Dependencies => "Dependencies",
            Self::Calls => "Calls",
            Self::Interstack => "Interstack",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overlay {
    Off,
    #[default]
    Findings,
    Blast,
}
impl std::fmt::Display for Overlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "Pitlord off",
            Self::Findings => "Pitlord findings",
            Self::Blast => "Blast radius",
        })
    }
}
impl Overlay {
    pub fn shows(self, f: &PitlordFinding) -> bool {
        self == Self::Findings || (self == Self::Blast && f.rule_id == "impact-blast-radius")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Count,
    Parameter,
    Type,
    Rename,
    Returns,
    ReturnCount,
    ReturnType,
    Behavior,
    Remove,
}
pub const CHANGES: [(Change, &str); 9] = [
    (Change::Count, "Change number of parameters"),
    (Change::Parameter, "Rename a parameter"),
    (Change::Type, "Change a parameter type"),
    (Change::Rename, "Rename the function"),
    (Change::Returns, "Change return values"),
    (Change::ReturnCount, "Change number of return values"),
    (Change::ReturnType, "Change the return type"),
    (Change::Behavior, "Change behavior"),
    (Change::Remove, "Remove the function"),
];

#[derive(Default, Debug)]
pub struct Block {
    pub name: String,
    pub members: Vec<usize>,
    pub level: usize,
    pub connections: usize,
    pub direct: usize,
    pub findings: Vec<usize>,
}
#[derive(Default, Debug)]
pub struct Link {
    pub counts: BTreeMap<String, usize>,
    pub example: usize,
}
impl Link {
    pub fn count(&self) -> usize {
        self.counts.values().sum()
    }
}
#[derive(Default, Debug)]
pub struct Network {
    pub blocks: Vec<Block>,
    pub links: BTreeMap<(usize, usize), Link>,
    pub reason: HashMap<usize, (&'static str, Option<u64>)>,
    pub affected: usize,
    pub direct: usize,
    pub uncertain: HashSet<usize>,
}

impl Network {
    fn connect(&mut self, from: usize, to: usize, edge: &GraphEdge) {
        self.blocks[from].connections += 1;
        self.blocks[to].connections += 1;
        let link = self.links.entry((from, to)).or_insert_with(|| Link {
            example: edge.source,
            ..Default::default()
        });
        *link.counts.entry(edge.kind.clone()).or_default() += 1;
    }
    pub fn mark(&mut self, c: &Catalog, findings: &[PitlordFinding], overlay: Overlay) {
        let mut paths: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, issue) in findings
            .iter()
            .enumerate()
            .filter(|(_, f)| overlay.shows(f))
        {
            paths.entry(&issue.path).or_default().push(i);
        }
        for block in &mut self.blocks {
            let files: HashSet<_> = block
                .members
                .iter()
                .map(|&m| c.nodes[m].path.as_str())
                .collect();
            block.findings = files
                .iter()
                .filter_map(|p| paths.get(p))
                .flatten()
                .copied()
                .collect();
            block.findings.sort_unstable();
        }
    }
}

// The sample, regional edges, findings and change traces all use the same
// partition, including when the chosen symbol is outside the star sample.
pub fn partition(nodes: &mut [GraphNode]) -> bool {
    let mut first = None;
    let nested = nodes
        .iter()
        .filter(|n| !n.path.starts_with('@') && n.path.contains('/'))
        .all(|n| *first.get_or_insert(n.cluster.as_str()) == n.cluster);
    for node in nodes {
        if contract(node) {
            node.cluster = format!("@{}", node.kind);
        } else if !node.path.starts_with('@') {
            node.cluster = region_name(&node.path, nested);
        }
    }
    nested
}

pub fn region_name(path: &str, nested: bool) -> String {
    let Some((top, rest)) = path.split_once('/') else {
        return path.to_owned();
    };
    if matches!(top, "crates" | "packages" | "services" | "apps")
        && let Some((package, _)) = rest.split_once('/')
    {
        return format!("{top}/{package}");
    }
    if nested {
        return rest.split('/').next().unwrap_or(rest).to_owned();
    }
    top.to_owned()
}

pub fn contract(node: &GraphNode) -> bool {
    node.path.starts_with("@interstack/") || node.path == "@interstack"
}

pub fn component(n: &GraphNode) -> bool {
    !n.path.starts_with('@') && !matches!(n.path.as_str(), "external" | "." | "")
}

fn relevant(edge: &GraphEdge, a: &GraphNode, b: &GraphNode, lens: Lens) -> bool {
    match lens {
        Lens::Calls => edge.kind == "calls" || edge.kind == "observed-calls",
        Lens::Dependencies => matches!(
            edge.kind.as_str(),
            "calls"
                | "observed-calls"
                | "imports"
                | "depends-on"
                | "implements"
                | "extends"
                | "references"
        ),
        Lens::Interstack => contract(a) || contract(b),
    }
}

pub fn architecture(c: &Catalog, lens: Lens) -> Network {
    architecture_filtered(c, lens, &[])
}

pub fn architecture_filtered(c: &Catalog, lens: Lens, mask: &[bool]) -> Network {
    let mut graph = Network::default();
    let mut names = HashMap::new();
    let mut owner = Vec::with_capacity(c.nodes.len());
    for (i, n) in c.nodes.iter().enumerate() {
        owner.push(
            ((mask.is_empty() || mask[i])
                && (component(n) || (lens == Lens::Interstack && contract(n))))
            .then(|| {
                let name = n.cluster.clone();
                let id = *names.entry(name.clone()).or_insert_with(|| {
                    graph.blocks.push(Block {
                        name,
                        ..Default::default()
                    });
                    graph.blocks.len() - 1
                });
                graph.blocks[id].members.push(i);
                id
            }),
        );
    }
    for e in &c.edges {
        if let (Some(a), Some(b)) = (owner[e.source], owner[e.target])
            && a != b
            && relevant(e, &c.nodes[e.source], &c.nodes[e.target], lens)
        {
            graph.connect(a, b, e);
        }
    }
    graph
}

pub fn positional(n: &GraphNode) -> bool {
    matches!(
        n.language.as_str(),
        "rust" | "go" | "java" | "javascript" | "typescript" | "c" | "cpp"
    )
}

pub fn local_rename(n: &GraphNode, changes: &BTreeSet<Change>) -> bool {
    positional(n) && changes.len() == 1 && changes.contains(&Change::Parameter)
}

#[derive(Debug, Clone)]
pub struct Scenario {
    pub changes: BTreeSet<Change>,
    pub parameter: Option<String>,
}
impl Default for Scenario {
    fn default() -> Self {
        Self {
            changes: BTreeSet::from([Change::Count]),
            parameter: None,
        }
    }
}

fn named_argument(u: &Usage, param: Option<&str>) -> bool {
    u.keywords.iter().any(|key| param.is_none_or(|p| p == key))
}

fn keyword_use(n: &GraphNode, u: &Usage, param: Option<&str>) -> Option<&'static str> {
    if positional(n) {
        None
    } else if named_argument(u, param) {
        Some("Named argument")
    } else if u.unpacked_arguments {
        Some("Forwarded keywords")
    } else {
        None
    }
}

fn type_use(u: &Usage, param: Option<&str>) -> Option<&'static str> {
    (u.positional || u.unpacked_arguments || named_argument(u, param))
        .then_some("Check argument types")
}

fn site_reason(
    change: Change,
    n: &GraphNode,
    u: &Usage,
    param: Option<&str>,
) -> Option<&'static str> {
    match change {
        Change::Parameter => keyword_use(n, u, param),
        Change::ReturnCount if u.shape => Some("Unpacks or forwards results"),
        Change::Returns if u.used => Some("Uses returned value"),
        Change::ReturnType if u.used => Some("Check result type"),
        Change::Count => Some("Check argument count"),
        Change::Rename => Some("Update function name"),
        Change::Type => type_use(u, param),
        Change::Behavior => Some("Check behavior"),
        Change::Remove => Some("Replace deleted call"),
        _ => None,
    }
}

impl Scenario {
    fn non_call(&self, kind: &str) -> bool {
        let has = |v| self.changes.contains(&v);
        let rename = has(Change::Rename) || has(Change::Remove);
        match kind {
            "references" | "implements" | "overrides" => {
                rename
                    || has(Change::Type)
                    || has(Change::Count)
                    || has(Change::ReturnType)
                    || has(Change::ReturnCount)
            }
            "imports" | "depends-on" | "passes-to" => rename,
            "reads-config" | "reads" => has(Change::Behavior) || has(Change::Remove),
            _ => false,
        }
    }
    fn review(
        &self,
        edge: &GraphEdge,
        root: &GraphNode,
        evidence: &Evidence,
    ) -> Option<(&'static str, Option<u64>, bool)> {
        if !edge.is_call() {
            return self
                .non_call(&edge.kind)
                .then_some(("Reference", None, false));
        }
        let Some(sites) = evidence.get(&edge.source) else {
            return Some(("Review call site", None, true));
        };
        for &change in &self.changes {
            for u in sites.iter().filter(|u| !u.uncertain) {
                if let Some(reason) = site_reason(change, root, u, self.parameter.as_deref()) {
                    return Some((
                        reason,
                        Some(u.line),
                        u.unpacked_arguments && change == Change::Parameter,
                    ));
                }
            }
        }
        sites
            .iter()
            .find(|u| u.uncertain)
            .map(|u| ("Review indirect or incomplete call", Some(u.line), true))
    }
}

/// Equal counts can conceal completely different call sites. Compare IDs before
/// assigning a shared letter. All later hops depend only on these first hops.
pub fn previews(
    c: &Catalog,
    seed: usize,
    parameter: &Option<String>,
    evidence: &Evidence,
) -> BTreeMap<Change, (char, usize)> {
    let mut sets: Vec<BTreeSet<usize>> = Vec::new();
    let mut previews = BTreeMap::new();
    for (change, _) in CHANGES {
        let scenario = Scenario {
            changes: [change].into(),
            parameter: parameter.clone(),
        };
        let mut hits = BTreeSet::new();
        if !local_rename(&c.nodes[seed], &scenario.changes) {
            for &id in &c.incoming[seed] {
                let edge = &c.edges[id];
                if edge.source != seed && scenario.review(edge, &c.nodes[seed], evidence).is_some()
                {
                    hits.insert(edge.source);
                }
            }
        }
        let count = hits.len();
        let group = sets.iter().position(|v| *v == hits).unwrap_or_else(|| {
            sets.push(hits);
            sets.len() - 1
        });
        previews.insert(change, ((b'A' + group as u8) as char, count));
    }
    previews
}

#[cfg(test)]
pub fn effects(c: &Catalog, seed: usize, scenario: &Scenario, evidence: &Evidence) -> Network {
    effects_filtered(c, seed, scenario, evidence, &[])
}

// Calculate the full blast radius first. A view filter must never turn an
// indirect effect into a direct call, or change the scenario totals.
pub fn effects_filtered(
    c: &Catalog,
    seed: usize,
    scenario: &Scenario,
    evidence: &Evidence,
    mask: &[bool],
) -> Network {
    let changes = &scenario.changes;
    let mut g = Network::default();
    let Some(root) = c.nodes.get(seed) else {
        return g;
    };
    g.blocks.push(Block {
        name: root.name.clone(),
        members: vec![seed],
        ..Default::default()
    });
    if changes.is_empty() || local_rename(root, changes) {
        return g;
    }
    let mut dist = HashMap::from([(seed, 0usize)]);
    let mut queue = VecDeque::from([seed]);
    let mut routes = Vec::new();
    let mut width = [0usize; 5];
    while let Some(current) = queue.pop_front() {
        let depth = dist[&current];
        if depth >= 4 {
            continue;
        }
        for &id in &c.incoming[current] {
            let edge = &c.edges[id];
            let decision = if depth == 0 {
                scenario.review(edge, root, evidence)
            } else {
                edge.is_call().then_some(("Downstream caller", None, false))
            };
            let Some((reason, line, uncertain)) = decision else {
                continue;
            };
            let next = edge.source;
            let next_depth = *dist.entry(next).or_insert_with(|| {
                queue.push_back(next);
                width[depth + 1] += 1;
                g.uncertain.insert(next);
                g.reason.insert(next, (reason, line));
                depth + 1
            });
            if next_depth != depth + 1 {
                continue;
            }
            if !uncertain && edge.kind != "possible-calls" && !g.uncertain.contains(&current) {
                g.uncertain.remove(&next);
            }
            routes.push(id);
        }
    }
    g.direct = width[1];
    g.affected = g.reason.len();
    group_routes(c, seed, &mut g, &routes, &dist, &width, mask);
    g
}

// Preserve individual functions and their exact branches on small layers.
// Wider layers are aggregated by caller file to keep large maps navigable.
fn group_routes(
    c: &Catalog,
    seed: usize,
    g: &mut Network,
    routes: &[usize],
    dist: &HashMap<usize, usize>,
    width: &[usize],
    mask: &[bool],
) {
    let mut groups = HashMap::new();
    let mut owner = HashMap::from([(seed, 0)]);
    for &id in routes {
        let edge = &c.edges[id];
        let next = edge.source;
        if !mask.is_empty() && !mask[next] {
            continue;
        }
        let level = dist[&next];
        let path = &c.nodes[next].path;
        let key = (level, path, (width[level] <= 6).then_some(next));
        let to = *owner.entry(next).or_insert_with(|| {
            let index = *groups.entry(key).or_insert_with(|| {
                let mut parts = path.rsplit('/');
                let file = parts.next().unwrap_or(path);
                let name = match parts.next() {
                    Some(parent)
                        if matches!(
                            file,
                            "mod.rs"
                                | "tests.rs"
                                | "lib.rs"
                                | "index.ts"
                                | "index.js"
                                | "__init__.py"
                        ) =>
                    {
                        format!("{parent}/{file}")
                    }
                    _ => file.to_owned(),
                };
                g.blocks.push(Block {
                    name,
                    level,
                    ..Default::default()
                });
                g.blocks.len() - 1
            });
            g.blocks[index].members.push(next);
            index
        });
        if let Some(&from) = owner.get(&edge.target) {
            g.connect(from, to, edge);
        }
    }
}

/// Collapse the already filtered routes, never the unfiltered dependency
/// graph. A caller counts once even when several shortest paths reach it.
pub fn affected_regions(c: &Catalog, effects: &Network) -> Network {
    let mut summary = Network::default();
    let mut groups = HashMap::new();
    let mut owner = Vec::new();
    for block in &effects.blocks {
        let name = &c.nodes[block.members[0]].cluster;
        let group = *groups.entry(name).or_insert_with(|| {
            summary.blocks.push(Block {
                name: name.clone(),
                level: block.level,
                ..Default::default()
            });
            summary.blocks.len() - 1
        });
        let region = &mut summary.blocks[group];
        region.level = region.level.min(block.level);
        // These totals describe the filtered view. The effects network
        // keeps the full scenario. Level zero is the retained target.
        if block.level != 0 {
            summary.affected += block.members.len();
        }
        if block.level == 1 {
            summary.direct += block.members.len();
            region.direct += block.members.len();
        }
        region.members.extend_from_slice(&block.members);
        owner.push(group);
    }
    for (&(a, b), link) in &effects.links {
        let (from, to) = (owner[a], owner[b]);
        if from == to {
            continue;
        }
        let merged = summary.links.entry((from, to)).or_default();
        for (kind, &count) in &link.counts {
            *merged.counts.entry(kind.clone()).or_default() += count;
            summary.blocks[from].connections += count;
            summary.blocks[to].connections += count;
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::test_graph, usage};
    use serde_json::json;

    #[test]
    fn a_discarded_call_does_not_hide_an_unresolved_alias() {
        let graph = test_graph(&json!({"nodes":[
            {"node_id":1,"name":"read","kind":"function","path":"lib.rs"},
            {"node_id":2,"name":"caller","kind":"function","path":"client.rs"}
        ],"edges":[{"source_node_id":2,"target_node_id":1,"relation":"calls"}]}));
        let source = "fn caller() -> i32 {\n read();\n let alias = read;\n alias()\n}";
        let sites = usage::scan(source, "client.rs", "read");
        let evidence = Evidence::from([(1, sites)]);
        let scenario = Scenario {
            changes: [Change::Returns].into(),
            parameter: None,
        };
        let result = effects(&graph.catalog, 0, &scenario, &evidence);
        assert_eq!(result.direct, 1);
        assert!(result.uncertain.contains(&1));
        assert_eq!(result.reason[&1].1, Some(3));
    }

    #[test]
    fn forwarding_preserves_the_downstream_blast_radius() {
        let graph = test_graph(&json!({"nodes":[
            {"node_id":1,"name":"fetch","kind":"function","path":"lib/results.py"},
            {"node_id":2,"name":"caller","kind":"function","path":"client.py"},
            {"node_id":3,"name":"outer","kind":"function","path":"app.py"}
        ],"edges":[
            {"source_node_id":2,"target_node_id":1,"relation":"calls"},
            {"source_node_id":3,"target_node_id":2,"relation":"calls"}
        ]}));
        let scenario = Scenario {
            changes: [Change::ReturnCount].into(),
            parameter: None,
        };
        for expression in ["fetch()", "(fetch())", "((fetch()))"] {
            let source = format!("def caller():\n    return {expression}\n");
            let sites = usage::scan(&source, "client.py", "fetch");
            let result = effects(&graph.catalog, 0, &scenario, &Evidence::from([(1, sites)]));
            assert_eq!((result.direct, result.affected), (1, 2), "{expression}");
            assert!(result.uncertain.is_empty());
        }
    }

    // Model direct callers that exercise different contracts plus an indirect
    // caller and a cycle. Parse the calls instead of mocking their use flags.
    fn fixture() -> (std::sync::Arc<Catalog>, Evidence) {
        let snippets = [
            "f(7)",
            "total = f(amount=7)",
            "x, y = f(3)",
            "value = f()",
            "value = f(tax=4)",
        ];
        let mut nodes = vec![json!({"node_id":0,"name":"f","path":"api/tax.py","kind":"function"})];
        let mut edges = Vec::new();
        let mut evidence = Evidence::new();
        for (i, src) in snippets.iter().enumerate() {
            evidence.insert(i + 1, usage::scan(src, "app.py", "f"));
        }
        for (n, kind) in [
            "calls",
            "calls",
            "calls",
            "calls",
            "calls",
            "imports",
            "references",
            "calls",
            "reads",
        ]
        .iter()
        .enumerate()
        {
            let id = n + 1;
            nodes.push(json!({"node_id":id,"name":format!("caller{id}"),"path":format!("shop/caller{id}.py")}));
            edges.push(
                json!({"source_node_id":id,"target_node_id":if id==8{3}else{0},"relation":kind}),
            );
        }
        edges.push(json!({"source_node_id":0,"target_node_id":8,"relation":"calls"}));
        (
            test_graph(&json!({"nodes":nodes,"edges":edges})).catalog,
            evidence,
        )
    }

    #[test]
    fn each_change_targets_the_relevant_evidence() {
        use Change::*;
        let (c, evidence) = fixture();
        let cases: &[(Change, &[usize])] = &[
            (Count, &[1, 2, 3, 4, 5, 7, 8]),
            (Parameter, &[2]),
            (Type, &[1, 2, 3, 7, 8]),
            (Rename, &[1, 2, 3, 4, 5, 6, 7, 8]),
            (Returns, &[2, 3, 4, 5, 8]),
            (ReturnCount, &[3, 7, 8]),
            (ReturnType, &[2, 3, 4, 5, 7, 8]),
            (Behavior, &[1, 2, 3, 4, 5, 8, 9]),
            (Remove, &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ];
        for &(change, expected) in cases {
            let s = Scenario {
                changes: [change].into(),
                parameter: Some("amount".into()),
            };
            let g = effects(&c, 0, &s, &evidence);
            let mut actual: Vec<_> = g.reason.keys().copied().collect();
            actual.sort_unstable();
            assert_eq!(actual, expected, "{change:?}");
        }
    }

    #[test]
    fn previews_group_identical_ids_and_separate_equal_counts() {
        let (c, e) = fixture();
        let groups = previews(&c, 0, &Some("amount".into()), &e);
        // Count and behavior have the same number, with different references.
        assert_eq!(groups[&Change::Count].1, groups[&Change::Behavior].1);
        assert_ne!(groups[&Change::Count].0, groups[&Change::Behavior].0);
        for (change, _) in CHANGES {
            let scenario = Scenario {
                changes: [change].into(),
                parameter: Some("amount".into()),
            };
            assert_eq!(groups[&change].1, effects(&c, 0, &scenario, &e).direct);
        }
        let graph = test_graph(
            &json!({"nodes":[{"node_id":1,"path":"lib.rs"},{"node_id":2,"path":"main.rs"}],
            "edges":[{"source_node_id":2,"target_node_id":1,"relation":"calls"}]}),
        );
        let p = previews(&graph.catalog, 0, &None, &Evidence::new());
        assert_eq!(p[&Change::Count], p[&Change::Rename]);
    }

    #[test]
    fn separate_small_branches_within_one_file_and_collapse_wide_layers() {
        let mut nodes = vec![json!({"node_id":0,"path":"crates/api/src/lib.rs","name":"target"})];
        let mut edges = vec![];
        for i in 1..=7 {
            nodes.push(
                json!({"node_id":i,"path":"crates/client/src/lib.rs","name":format!("use_{i}")}),
            );
            edges.push(json!({"source_node_id":i,"target_node_id":0,"relation":"calls"}));
            let c = test_graph(&json!({"nodes":nodes,"edges":edges})).catalog;
            let g = effects(&c, 0, &Scenario::default(), &Evidence::new());
            assert_eq!(g.direct, i);
            assert_eq!(g.blocks.len(), if i <= 6 { i + 1 } else { 2 });
            assert_eq!(architecture(&c, Lens::Calls).links.len(), 1);
        }
    }

    #[test]
    fn combined_changes_union_sites_and_only_propagate_through_matching_paths() {
        let (c, evidence) = fixture();
        let mut s = Scenario {
            changes: [Change::Parameter, Change::ReturnCount].into(),
            parameter: Some("tax".into()),
        };
        let g = effects(&c, 0, &s, &evidence);
        assert_eq!((g.direct, g.affected), (3, 4));
        assert!(g.reason.contains_key(&5) && !g.reason.contains_key(&2));
        assert!(g.blocks.iter().any(|b| b.level == 2 && b.members == [8]));
        s.changes.clear();
        assert_eq!(effects(&c, 0, &s, &evidence).affected, 0);
    }

    #[test]
    fn positional_renames_do_not_affect_rust_callers_and_unknown_syntax_is_flagged() {
        let mut g = test_graph(
            &json!({"nodes":[{"node_id":0,"path":"lib.rs"},{"node_id":1,"path":"main.rs"}],
            "edges":[{"source_node_id":1,"target_node_id":0,"relation":"calls"}]}),
        );
        let s = Scenario {
            changes: [Change::Parameter].into(),
            parameter: Some("size".into()),
        };
        assert_eq!(effects(&g.catalog, 0, &s, &Evidence::new()).affected, 0);
        let c = std::sync::Arc::get_mut(&mut g.catalog).unwrap();
        c.nodes[0].language = "python".into();
        assert!(effects(c, 0, &s, &Evidence::new()).uncertain.contains(&1));
    }

    #[test]
    fn architecture_deduplicates_components_keeps_direction_and_distinguishes_interstack() {
        let (c, _) = fixture();
        let g = architecture(&c, Lens::Dependencies);
        assert_eq!(g.links.len(), 2);
        assert!(g.links[&(1, 0)].count() > g.links[&(0, 1)].count());
        assert!(architecture(&c, Lens::Interstack).links.is_empty());
        let app = test_graph(
            &json!({"nodes":[{"node_id":0,"path":"a/app.py"},{"node_id":1,"path":"@interstack/config/key","kind":"config-key"}],
            "edges":[{"source_node_id":0,"target_node_id":1,"relation":"reads-config"}]}),
        );
        assert_eq!(
            architecture(&app.catalog, Lens::Interstack).links[&(0, 1)].count(),
            1
        );
        assert!(architecture(&app.catalog, Lens::Calls).links.is_empty());
    }
    #[test]
    fn region_totals_and_directions_come_only_from_the_filtered_paths() {
        let (c, ev) = fixture();
        let changes = Scenario {
            changes: [Change::ReturnCount].into(),
            parameter: None,
        };
        let g = effects(&c, 0, &changes, &ev);
        let summary = affected_regions(&c, &g);
        assert_eq!(summary.blocks.len(), 2);
        assert_eq!(summary.blocks[0].name, "api");
        assert_eq!(summary.blocks[1].name, "shop");
        assert_eq!(summary.blocks[1].direct, 2);
        assert_eq!(summary.blocks[1].members.len(), 3);
        assert_eq!(summary.links.len(), 1);
        assert_eq!(summary.links[&(0, 1)].count(), 2);
        assert_eq!(
            summary
                .blocks
                .iter()
                .map(|b| b.members.len())
                .sum::<usize>(),
            g.affected + 1
        );
        let local = effects(
            &c,
            0,
            &Scenario {
                changes: BTreeSet::new(),
                parameter: None,
            },
            &ev,
        );
        let single = affected_regions(&c, &local);
        assert_eq!(single.blocks.len(), 1);
        assert_eq!((single.affected, single.direct), (0, 0));
        assert!(single.links.is_empty());
    }

    #[test]
    fn filtered_summary_excludes_target_but_preserves_hidden_hop_distances() {
        let (c, ev) = fixture();
        let scenario = Scenario {
            changes: [Change::ReturnCount].into(),
            parameter: None,
        };
        let all = effects(&c, 0, &scenario, &ev);
        let mut mask = vec![false; c.nodes.len()];
        for depth in [2, 1, 0] {
            let block = all.blocks.iter().find(|b| b.level == depth).unwrap();
            mask[block.members[0]] = true;
            let fx = effects_filtered(&c, 0, &scenario, &ev, &mask);
            assert_eq!((fx.affected, fx.direct), (all.affected, all.direct));
            let visible = affected_regions(&c, &fx);
            let expected = if depth == 2 { (1, 0) } else { (2, 1) };
            assert_eq!((visible.affected, visible.direct), expected);
        }
    }
}
