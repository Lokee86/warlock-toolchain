//! Locate a star without replacing a selection, changing a scenario or filtering the map.
use crate::{
    App, Message, explorer, filters,
    graph_canvas::short,
    model::{GraphData, GraphNode},
    network, theme,
};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{
    Space, button, column, container, mouse_area, operation, row, stack, text, text_input,
};
use iced::{Alignment, Element, Length, Subscription, Task};

const INPUT: &str = "graph-find";
const PAGE: usize = 5;

#[derive(Debug, Clone)]
pub enum Action {
    Focus,
    Query(String),
    Move(isize),
    Pick(usize),
    Center,
    Clear,
    Dismiss,
    ToggleFilters,
    Filter(filters::Change),
}

#[derive(Default)]
pub struct State {
    index: Vec<Entry>,
    query: String,
    hits: Vec<usize>,
    cursor: usize,
    pin: Option<usize>,
    show_filters: bool,
    pub filters: filters::Filters,
}

struct Entry {
    node: usize,
    key: String,
    file: bool,
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Entry {
    fn name<'a>(&self, n: &'a GraphNode) -> &'a str {
        if self.file {
            basename(&n.path)
        } else {
            &n.name
        }
    }

    fn rank(
        &self,
        n: &GraphNode,
        needle: &str,
        paths: &std::collections::HashSet<&str>,
    ) -> Option<(u8, u64)> {
        let title = if self.file {
            basename(&self.key)
        } else {
            &self.key
        };
        let rank = if title == needle || self.key == needle {
            0
        } else if title.starts_with(needle) {
            1
        } else if title.contains(needle) {
            2
        } else if !paths.contains(n.path.as_str()) {
            return None;
        } else if self.file {
            3
        } else if explorer::function(n) {
            // Within a file, show targets in source order.
            return Some((4, n.line.unwrap_or(u64::MAX)));
        } else {
            return None;
        };
        Some((rank, title.len() as u64))
    }

    fn location(&self, n: &GraphNode) -> String {
        if !self.file
            && let Some(line) = n.line
        {
            return format!("{}:{line}", n.path);
        }
        n.path.clone()
    }

    fn kind<'a>(&self, n: &'a GraphNode) -> &'a str {
        if self.file { "file" } else { &n.kind }
    }
}

impl State {
    pub fn new(graph: &GraphData) -> Self {
        let mut index = Vec::with_capacity(graph.nodes.len());
        let mut files: std::collections::HashMap<_, _> =
            graph.paths.iter().map(|(p, &i)| (p.as_str(), i)).collect();
        for (i, n) in graph.nodes.iter().enumerate() {
            if n.kind == "file" {
                files.insert(n.path.as_str(), i);
            } else {
                index.push(Entry {
                    node: i,
                    key: n.name.to_lowercase(),
                    file: false,
                });
            }
        }
        // Some adapters export symbols without separate file nodes. Anchor
        // each such file once at its first indexed symbol in the same region.
        for (path, i) in files {
            if network::component(&graph.nodes[i]) && graph.nodes[i].kind != "directory" {
                index.push(Entry {
                    node: i,
                    key: path.replace('\\', "/").to_lowercase(),
                    file: true,
                });
            }
        }
        Self {
            index,
            ..Default::default()
        }
    }

    pub fn searching(&self) -> bool {
        !self.query.is_empty()
    }

    pub fn dismiss(&mut self) {
        self.query.clear();
        self.hits.clear();
        self.cursor = 0;
    }

    pub fn clear_pin(&mut self) {
        self.pin = None;
    }

    fn pinned(&self) -> Option<&Entry> {
        self.pin.map(|i| &self.index[i])
    }

    pub fn located(&self) -> Option<usize> {
        self.pinned().map(|e| e.node)
    }

    pub fn label(&self, graph: &GraphData) -> Option<String> {
        let entry = self.pinned()?;
        Some(short(entry.name(&graph.nodes[entry.node]), 32))
    }

    pub fn search(&mut self, graph: &GraphData, query: String) {
        self.dismiss();
        let needle = query.trim().replace('\\', "/").to_lowercase();
        self.query = query;
        if needle.is_empty() {
            return;
        }
        // Match each normalized path once. Keep the file pin and offer
        // its callable symbols even if the query omits their names.
        let paths: std::collections::HashSet<_> = self
            .index
            .iter()
            .filter(|e| e.file && e.key.contains(&needle))
            .map(|e| graph.nodes[e.node].path.as_str())
            .collect();
        let mut matches = Vec::new();
        for (i, e) in self.index.iter().enumerate() {
            let n = &graph.nodes[e.node];
            let Some((rank, order)) = e.rank(n, &needle, &paths) else {
                continue;
            };
            let secondary = !e.file && !explorer::function(n);
            matches.push((
                (rank, secondary, !self.filters.allows(e.node), order, e.node),
                i,
            ));
        }
        matches.sort_unstable_by_key(|&(key, _)| key);
        self.hits.extend(matches.into_iter().map(|(_, i)| i));
    }

    pub fn pick(&mut self, position: usize) -> bool {
        let Some(&hit) = self.hits.get(position) else {
            return false;
        };
        self.pin = Some(hit);
        self.dismiss();
        true
    }
}

fn center(app: &mut App) {
    let Some(i) = app.finder.located() else {
        return;
    };
    let g = &app.snapshot.graph;
    let n = &g.nodes[i];
    let radius = g
        .territories
        .iter()
        .find(|t| t.name == n.cluster)
        .map_or(60., |t| t.radius);
    app.camera.focus_point(n.x, n.y, n.z);
    app.camera.goal_distance = Some((radius * 2.).clamp(85., 215.).min(app.camera.distance));
    app.explorer.hovered = None;
    app.hovered_node = None;
    app.graph_cache.clear();
}

pub fn update(app: &mut App, action: Action) -> Task<Message> {
    let state = &mut app.finder;
    match action {
        Action::Focus => return operation::focus(INPUT).chain(operation::select_all(INPUT)),
        Action::Query(q) => state.search(&app.snapshot.graph, q),
        Action::Move(by) => {
            state.cursor = state
                .cursor
                .saturating_add_signed(by)
                .min(state.hits.len().saturating_sub(1));
            return operation::focus(INPUT);
        }
        Action::Pick(pos) => {
            if state.pick(pos) {
                center(app);
            }
        }
        Action::Center => center(app),
        Action::Dismiss => state.dismiss(),
        Action::Clear => {
            state.clear_pin();
            app.graph_cache.clear();
        }
        Action::ToggleFilters => {
            state.dismiss();
            state.show_filters = !state.show_filters;
        }
        Action::Filter(change) => {
            state.dismiss();
            let region = if let filters::Change::Region(Some(name)) = &change {
                app.snapshot
                    .graph
                    .territories
                    .iter()
                    .position(|t| &t.name == name)
            } else {
                None
            };
            state.filters.apply(&app.snapshot, change);
            explorer::filters_changed(app);
            if let Some(region) = region {
                let t = &app.snapshot.graph.territories[region];
                app.camera.focus_point(t.cx, t.cy, t.cz);
                app.camera.goal_distance =
                    Some((t.radius * 2.65).clamp(12., crate::camera::FIT_DISTANCE));
            }
        }
    }
    Task::none()
}

fn msg(a: Action) -> Message {
    Message::Find(a)
}

pub fn keys(searching: bool) -> Subscription<Message> {
    if searching {
        iced::event::listen_with(|event, _, _| {
            let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            else {
                return None;
            };
            Some(msg(match key.as_ref() {
                Key::Named(Named::ArrowUp) => Action::Move(-1),
                Key::Named(Named::ArrowDown) => Action::Move(1),
                Key::Named(Named::Escape) => Action::Dismiss,
                Key::Character("f") if modifiers.command() => Action::Focus,
                _ => return None,
            }))
        })
    } else {
        iced::event::listen_with(|event, status, _| {
            let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            else {
                return None;
            };
            if key.as_ref() == Key::Character("f") && modifiers.command() {
                return Some(msg(Action::Focus));
            }
            (status == iced::event::Status::Ignored)
                .then(|| crate::graph_key_message(&key))
                .flatten()
        })
    }
}

pub fn narrow(app: &App) -> bool {
    app.window_size.width < if app.explorer.expanded { 830. } else { 1050. }
}

pub fn bar(app: &App) -> Element<'_, Message> {
    let state = &app.finder;
    let label = if state.filters.active() && !state.show_filters {
        format!("Filters · {} active", state.filters.active_count())
    } else {
        "Filters".to_string()
    };
    let shortcut = if cfg!(target_os = "macos") {
        "Find function or file…    Cmd+F"
    } else {
        "Find function or file…    Ctrl+F"
    };
    let input = text_input(shortcut, &state.query)
        .id(INPUT)
        .on_input(|q| msg(Action::Query(q)))
        .on_submit(msg(Action::Pick(state.cursor)))
        .padding([7, 10])
        .size(13)
        .style(theme::search_input_style);
    row![
        input,
        button(text(label).size(13))
            .padding([7, 10])
            .style(theme::nav_button_style(
                state.show_filters || state.filters.active()
            ))
            .on_press(msg(Action::ToggleFilters))
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .spacing(6)
    .into()
}

fn tail(value: &str, limit: usize) -> String {
    let len = value.chars().count();
    if len > limit {
        format!(
            "…{}",
            value.chars().skip(len + 1 - limit).collect::<String>()
        )
    } else {
        value.to_string()
    }
}

fn pinned<'a>(app: &'a App, e: &Entry) -> Element<'a, Message> {
    let n = &app.snapshot.graph.nodes[e.node];
    let mut controls = row![
        button(text(short(e.name(n), 28)).size(13).style(theme::gold))
            .padding([4, 8])
            .style(theme::subtle_button_style)
            .on_press(msg(Action::Center)),
        text(e.kind(n)).size(12).style(theme::accent),
        text(tail(&e.location(n), if narrow(app) { 30 } else { 56 }))
            .size(12)
            .style(theme::muted)
            .width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if !app.finder.filters.allows(e.node) {
        controls = controls.push(text("Outside filters").size(12).style(theme::gold));
    }
    if !e.file
        && let Some(reason) = app.explorer.effect_at(e.node)
    {
        controls = controls.push(text(reason).size(12).style(theme::accent));
    }
    if network::component(n) && n.kind != "directory" {
        controls = controls.push(
            button(text("Source").size(12))
                .padding([5, 9])
                .style(theme::subtle_button_style)
                .on_press(Message::OpenSource {
                    path: n.path.clone(),
                    line: if e.file { None } else { n.line },
                    node: Some(e.node),
                }),
        );
    }
    if !e.file && explorer::function(n) {
        controls = controls.push(
            button(text("Model change").size(12))
                .padding([5, 9])
                .style(theme::primary_button_style)
                .on_press(Message::Explore(explorer::Action::Choose(e.node))),
        );
    }
    controls
        .push(
            button(text("Clear").size(12))
                .padding([5, 9])
                .style(theme::subtle_button_style)
                .on_press(msg(Action::Clear)),
        )
        .into()
}

pub fn surround<'a>(
    app: &'a App,
    toolbar: Element<'a, Message>,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    let state = &app.finder;
    let mut header = column![toolbar].spacing(8);
    if narrow(app) {
        header = header.push(bar(app));
    }
    let mut body = column![].height(Length::Fill);
    if state.show_filters {
        body = body.push(
            container(filters::bar(app))
                .padding([6, 14])
                .width(Length::Fill)
                .style(theme::rail_style),
        );
    }
    if let Some(e) = state.pinned() {
        body = body.push(
            container(pinned(app, e))
                .padding([5, 14])
                .width(Length::Fill)
                .style(theme::card_style),
        );
    }
    let mut layers = stack![body.push(content)]
        .width(Length::Fill)
        .height(Length::Fill);
    if !state.query.trim().is_empty() {
        let dismiss = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(msg(Action::Dismiss));
        let left = if narrow(app) { 14. } else { 296. };
        layers = layers
            .push(dismiss)
            .push(container(results(app)).padding(iced::Padding::default().left(left)));
    }
    column![
        container(header)
            .padding([8, 14])
            .width(Length::Fill)
            .style(theme::rail_style),
        layers
    ]
    .height(Length::Fill)
    .into()
}

fn results(app: &App) -> Element<'_, Message> {
    let s = &app.finder;
    let total = s.hits.len();
    let start = s.cursor / PAGE * PAGE;
    let end = (start + PAGE).min(total);
    let title = match total {
        0 => "No matches in the loaded graph".to_owned(),
        1 => "1 result".to_owned(),
        2..=PAGE => format!("{total} results"),
        _ => format!(
            "{}–{} of {} results",
            crate::labels::number(start + 1),
            crate::labels::number(end),
            crate::labels::number(total)
        ),
    };
    let mut header = row![text(title).size(13).style(theme::gold).width(Length::Fill)]
        .spacing(6)
        .align_y(Alignment::Center);
    if total > 0 {
        header = header.push(text("Enter to zoom").size(12).style(theme::muted));
    }
    if total > PAGE {
        for (label, by, enabled) in [
            ("Prev", -(PAGE as isize), start > 0),
            ("Next", PAGE as isize, end < total),
        ] {
            header = header.push(
                button(text(label).size(12))
                    .padding([4, 7])
                    .style(theme::subtle_button_style)
                    .on_press_maybe(enabled.then(|| msg(Action::Move(by)))),
            );
        }
    }
    let close = button(text("Esc").size(12))
        .padding([4, 7])
        .style(theme::subtle_button_style)
        .on_press(msg(Action::Dismiss));
    let mut panel = column![header.push(close)].spacing(4);
    for pos in start..end {
        let e = &s.index[s.hits[pos]];
        let n = &app.snapshot.graph.nodes[e.node];
        let entry = column![
            row![
                text(short(e.name(n), 44)).size(14).width(Length::Fill),
                text(e.kind(n)).size(12).style(theme::accent)
            ]
            .align_y(Alignment::Center),
            text(tail(&e.location(n), 66)).size(11).style(theme::muted)
        ]
        .spacing(3);
        panel = panel.push(
            button(entry)
                .padding([7, 10])
                .style(theme::nav_button_style(pos == s.cursor))
                .width(Length::Fill)
                .on_press(msg(Action::Pick(pos))),
        );
    }
    container(panel)
        .width(485)
        .padding(10)
        .style(|t| {
            let mut panel = theme::selected_card_style(t);
            panel.background = Some(theme::colors(t).rail.into());
            panel
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_graph;
    use serde_json::json;

    #[test]
    fn path_search_offers_the_file_then_its_change_targets_once() {
        let graph = test_graph(&json!({"nodes":[
            {"node_id":1,"name":"fetch","kind":"function","path":"lib/results.py","line":9},
            {"node_id":2,"name":"pack","kind":"method","path":"lib/results.py","line":3},
            {"node_id":3,"name":"results.py","kind":"file","path":"lib/results.py"},
            {"node_id":4,"name":"other","kind":"function","path":"other/lib.py"}
        ]}));
        let mut state = State::new(&graph);
        for path in ["lib/results.py", r"LIB\results", "results.py"] {
            state.search(&graph, path.into());
            let entries: Vec<_> = state.hits.iter().map(|&i| &state.index[i]).collect();
            assert_eq!(entries.len(), 3);
            assert!(entries[0].file);
            assert!(
                entries[1..]
                    .iter()
                    .all(|e| !e.file && explorer::function(&graph.nodes[e.node]))
            );
            assert!(state.pick(2));
            assert_eq!(state.label(&graph).as_deref(), Some("fetch"));
        }
    }

    #[test]
    fn functions_outrank_imports_and_each_path_has_one_file_result() {
        let graph = test_graph(&json!({"nodes":[
            {"node_id":1,"name":"run","kind":"import","path":"app/main.py"},
            {"node_id":2,"name":"runner","kind":"function","path":"app/main.py"},
            {"node_id":3,"name":"run","kind":"function","path":"lib/run.py","line":24},
            {"node_id":4,"name":"run.py","kind":"file","path":"lib/run.py"},
            {"node_id":5,"name":"run","kind":"method","path":"other/run.py","line":7}
        ]}));
        let mut state = State::new(&graph);
        state.search(&graph, " RuN ".into());
        let ids: Vec<_> = state.hits.iter().map(|&i| state.index[i].node).collect();
        assert_eq!(&ids[..3], &[2, 4, 0]);
        assert!(state.pick(1));
        assert_eq!(state.located(), Some(4));
        state.search(&graph, "RUN.py".into());
        assert_eq!(state.hits.len(), 4);
        let kinds: Vec<_> = state.hits.iter().map(|&i| state.index[i].file).collect();
        assert_eq!(kinds, [true, true, false, false]);
        assert!(state.pick(0));
        assert_eq!(state.located(), Some(3));
        state.search(&graph, r"app\main.py".into());
        assert_eq!(state.hits.len(), 2);
        assert!(state.pick(0));
        assert_eq!(state.label(&graph).as_deref(), Some("main.py"));
        state.search(&graph, "missing".into());
        assert!(!state.pick(0));
        state.dismiss();
        assert_eq!(state.located(), Some(0));
    }
}
