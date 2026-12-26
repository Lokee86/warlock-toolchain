//! Explicit visibility controls shared by the star field and both region maps.
use crate::{
    App, Message, explorer, finder,
    labels::{hint, quantity},
    model::{GraphData, GraphNode, WorkspaceSnapshot},
    network, theme,
};
use iced::widget::{button, pick_list, row, text};
use iced::{Alignment, Element, Length};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq, Eq, Copy)]
pub enum Group {
    #[default]
    All,
    Functions,
    Types,
    Files,
    Called,
    Isolated,
    Contracts,
    Flagged,
}

impl std::fmt::Display for Group {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::All => "All nodes",
            Self::Functions => "Functions & methods",
            Self::Types => "Types & interfaces",
            Self::Files => "Files & modules",
            Self::Called => "Has callers",
            Self::Isolated => "Isolated",
            Self::Contracts => "Interstack contracts",
            Self::Flagged => "Nodes in flagged files",
        })
    }
}

#[derive(Debug, Clone)]
pub enum Change {
    Group(Group),
    Kind(Option<String>),
    Language(Option<String>),
    Region(Option<String>),
    Reset,
}

#[derive(Default)]
pub struct Filters {
    group: Group,
    kind: Option<String>,
    language: Option<String>,
    region: Option<String>,
    pub mask: Vec<bool>,
    buckets: Vec<Vec<usize>>,
    count: usize,
}

impl Filters {
    pub fn active_count(&self) -> usize {
        [
            self.group != Group::All,
            self.kind.is_some(),
            self.language.is_some(),
            self.region.is_some(),
        ]
        .into_iter()
        .filter(|v| *v)
        .count()
    }

    pub fn active(&self) -> bool {
        !self.mask.is_empty()
    }

    pub fn allows(&self, i: usize) -> bool {
        !self.active() || self.mask.get(i).copied().unwrap_or(false)
    }

    pub fn members<'a>(&'a self, graph: &'a GraphData, region: usize) -> &'a [usize] {
        if self.active() {
            &self.buckets[region]
        } else {
            &graph.territories[region].members
        }
    }

    pub fn count(&self, graph: &GraphData) -> usize {
        if self.active() {
            self.count
        } else {
            graph.nodes.len()
        }
    }

    fn matches(&self, n: &GraphNode) -> bool {
        self.kind.as_ref().is_none_or(|k| *k == n.kind)
            && self.language.as_ref().is_none_or(|l| *l == n.language)
            && self.region.as_ref().is_none_or(|r| *r == n.cluster)
    }

    // Preserve each region's detail order, including nodes outside the overview.
    // Rebuild only on a filter edit, never when orbiting or searching.
    pub fn apply(&mut self, snapshot: &WorkspaceSnapshot, change: Change) {
        match change {
            Change::Group(g) => self.group = g,
            Change::Kind(k) => self.kind = k,
            Change::Language(l) => self.language = l,
            Change::Region(r) => self.region = r,
            Change::Reset => *self = Self::default(),
        }
        if self.active_count() == 0 {
            *self = Self::default();
            return;
        }
        let graph = &snapshot.graph;
        let flagged: HashSet<_> = snapshot.findings.iter().map(|f| f.path.as_str()).collect();
        self.mask = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                self.matches(n)
                    && match self.group {
                        Group::All => true,
                        Group::Functions => explorer::function(n),
                        Group::Types => matches!(
                            n.kind.as_str(),
                            "type"
                                | "struct"
                                | "class"
                                | "interface"
                                | "trait"
                                | "protocol"
                                | "enum"
                                | "union"
                                | "type_alias"
                                | "type-alias"
                        ),
                        Group::Files => matches!(n.kind.as_str(), "file" | "module" | "package"),
                        Group::Called => graph.incoming[i].iter().any(|&e| {
                            matches!(
                                graph.edges[e].kind.as_str(),
                                "calls" | "observed-calls" | "possible-calls"
                            )
                        }),
                        Group::Isolated => n.degree == 0,
                        Group::Contracts => network::contract(n),
                        Group::Flagged => flagged.contains(n.path.as_str()),
                    }
            })
            .collect();
        self.buckets = graph
            .territories
            .iter()
            .map(|t| {
                t.members
                    .iter()
                    .copied()
                    .filter(|&i| self.mask[i])
                    .collect()
            })
            .collect();
        self.count = self.mask.iter().filter(|&&visible| visible).count();
    }
}

fn message(change: Change) -> Message {
    Message::Find(finder::Action::Filter(change))
}

fn selector<'a>(
    all: &'static str,
    options: impl Iterator<Item = &'a String>,
    selected: &Option<String>,
    change: fn(Option<String>) -> Change,
) -> Element<'static, Message> {
    let choices = std::iter::once(all.to_string())
        .chain(options.cloned())
        .collect::<Vec<_>>();
    pick_list(
        choices,
        Some(selected.clone().unwrap_or_else(|| all.to_owned())),
        move |value| message(change((value != all).then_some(value))),
    )
    .width(Length::Fill)
    .text_size(12)
    .padding([6, 8])
    .style(theme::dropdown)
    .menu_style(theme::menu)
    .into()
}

pub fn bar(app: &App) -> Element<'_, Message> {
    let filters = &app.finder.filters;
    let graph = &app.snapshot.graph;
    let mut groups = vec![
        Group::All,
        Group::Functions,
        Group::Types,
        Group::Files,
        Group::Called,
        Group::Isolated,
        Group::Contracts,
    ];
    if app.snapshot.findings_error.is_none() {
        groups.push(Group::Flagged);
    }
    let mut regions = graph
        .territories
        .iter()
        .map(|t| &t.name)
        .collect::<Vec<_>>();
    regions.sort();
    row![
        pick_list(groups, Some(filters.group), |group| message(Change::Group(
            group
        )))
        .text_size(12)
        .padding([6, 8])
        .style(theme::dropdown)
        .menu_style(theme::menu),
        selector("All kinds", graph.kinds.iter(), &filters.kind, Change::Kind),
        selector(
            "All languages",
            graph.languages.keys(),
            &filters.language,
            Change::Language
        ),
        selector(
            "All regions",
            regions.into_iter(),
            &filters.region,
            Change::Region
        ),
        hint(
            text(format!("{} in graph", quantity(filters.count(graph), "node"))).size(12).style(theme::gold),
            "Nodes matching every filter across the loaded graph. What if? shows the affected subset separately. Flagged files include all nodes in files with a Pitlord finding.",
        ),
        button(text("Reset").size(12))
            .padding([6, 9])
            .style(theme::subtle_button_style)
            .on_press_maybe(filters.active().then(|| message(Change::Reset)))
    ]
    .align_y(Alignment::Center)
    .spacing(8)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PitlordFinding, test_graph};

    #[test]
    fn caller_filter_excludes_message_traffic() {
        let snapshot = WorkspaceSnapshot {
            graph: test_graph(&serde_json::json!({"nodes":[
                {"node_id":0,"name":"emit","kind":"function","path":"src/client.rs"},
                {"node_id":1,"name":"events","kind":"channel","path":"@interstack/events"},
                {"node_id":2,"name":"log","kind":"function","path":"src/log.rs"}
            ],"edges":[
                {"source_node_id":0,"target_node_id":1,"relation":"publishes"},
                {"source_node_id":0,"target_node_id":2,"relation":"observed-calls"}
            ]})),
            ..Default::default()
        };
        let mut filters = Filters::default();
        filters.apply(&snapshot, Change::Group(Group::Called));
        assert!(!filters.allows(1));
        assert!(filters.allows(2));
    }

    #[test]
    fn groups_match_different_nodes_and_filters_intersect_in_region_order() {
        let graph = test_graph(&serde_json::json!({"nodes":[
            {"node_id":0,"name":"run","kind":"method","path":"lib/a.rs","language":"rust"},
            {"node_id":1,"name":"Shape","kind":"trait","path":"lib/a.rs","language":"rust"},
            {"node_id":2,"name":"invoke","kind":"function","path":"app/main.py","language":"python"},
            {"node_id":3,"name":"a.rs","kind":"file","path":"lib/a.rs","language":"rust"},
            {"node_id":4,"name":"KEY","kind":"config-key","path":"@interstack/config"}
        ],"edges":[{"source_node_id":2,"target_node_id":0,"relation":"calls"}]}));
        let snapshot = WorkspaceSnapshot {
            graph,
            findings: vec![PitlordFinding {
                path: "lib/a.rs".into(),
                severity: "high".into(),
                rule_id: "test".into(),
                summary: String::new(),
                line: None,
            }],
            ..Default::default()
        };
        let mut filters = Filters::default();
        for (group, expected) in [
            (Group::Types, vec![1]),
            (Group::Files, vec![3]),
            (Group::Called, vec![0]),
            (Group::Isolated, vec![1, 3, 4]),
            (Group::Contracts, vec![4]),
            (Group::Flagged, vec![0, 1, 3]),
            (Group::Functions, vec![0, 2]),
        ] {
            filters.apply(&snapshot, Change::Group(group));
            let ids: Vec<_> = (0..5).filter(|&i| filters.allows(i)).collect();
            assert_eq!(ids, expected, "{group}");
        }
        let g = &snapshot.graph;
        filters.apply(&snapshot, Change::Language(Some("rust".into())));
        assert_eq!(filters.count(g), 1);
        assert_eq!(filters.active_count(), 2);
        let region = g
            .territories
            .iter()
            .position(|t| t.name == g.nodes[0].cluster)
            .unwrap();
        assert_eq!(filters.members(g, region), &[0]);
        filters.apply(&snapshot, Change::Kind(Some("function".into())));
        assert_eq!(filters.count(g), 0);
        assert_eq!(filters.active_count(), 3);
        filters.apply(&snapshot, Change::Reset);
        assert_eq!(filters.count(g), 5);
        assert_eq!(filters.active_count(), 0);
        assert!(!filters.active());
        assert_eq!(filters.members(g, region), g.territories[region].members);
    }
}
