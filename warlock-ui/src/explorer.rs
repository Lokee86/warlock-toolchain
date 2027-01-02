//! Map controls, scenario selection and relationship evidence.
use crate::{
    App, Message, art,
    catalog::Catalog,
    labels::{hint, hint_at, number, quantity},
    model::{GraphNode, ViewTab},
    network::{self, CHANGES, Change, Lens, Network, Overlay, Scenario},
    regions::Layer,
    theme,
    usage::Evidence,
};
use iced::widget::{
    Column, Space, button, checkbox, column, container, pick_list, row, scrollable, text,
};
use iced::{Alignment, Element, Length, Task};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Architecture,
    Constellation,
    Effects,
}
#[derive(Debug, Clone)]
pub enum Action {
    Mode(Mode),
    Lens(Lens),
    Overlay(Overlay),
    Select(Option<usize>),
    Choose(usize),
    PickAnother,
    MoreEffects,
    Expand,
    Focus,
    Change(Change, bool),
    Parameter(String),
    Evidence(u64, Result<Arc<Evidence>, String>),
    OpenFindings,
    Inspect(usize),
}
#[derive(Default)]
pub struct State {
    pub mode: Mode,
    pub overlay: Overlay,
    pub expanded: bool,
    pub hovered: Option<usize>,
    lens: Lens,
    architecture: Network,
    effects: Network,
    regions: Network,
    detail: Option<usize>,
    more: usize,
    selected: Option<usize>,
    seed: Option<usize>,
    picking: bool,
    scenario: Scenario,
    parameters: Vec<String>,
    previews: std::collections::BTreeMap<Change, (char, usize)>,
    evidence: Arc<Evidence>,
    request: u64,
    pending: bool,
    error: Option<String>,
}

impl State {
    pub fn reset(&mut self, snapshot: &crate::model::WorkspaceSnapshot) {
        let request = self.request + 1;
        *self = Self {
            request,
            mode: self.mode,
            overlay: self.overlay,
            lens: self.lens,
            ..Default::default()
        };
        self.architecture = network::architecture(&snapshot.graph.catalog, self.lens);
        self.architecture
            .mark(&snapshot.graph.catalog, &snapshot.findings, self.overlay);
    }
    pub fn is_pending(&self) -> bool {
        self.pending
    }

    fn modeling(&self) -> bool {
        self.mode == Mode::Effects && !self.picking && self.seed.is_some()
    }
    pub fn effect_at(&self, i: usize) -> Option<&'static str> {
        if !self.modeling() {
            return None;
        }
        if self.seed == Some(i) {
            return Some("Change target");
        }
        if self.pending {
            return Some("Checking…");
        }
        Some(
            self.effects
                .reason
                .get(&i)
                .map_or("Outside estimate", |&(reason, _)| reason),
        )
    }
    pub fn fit(&mut self) {
        if self.modeling() {
            self.selected = None;
            self.detail = None;
            self.more = 0;
            self.hovered = None;
        }
    }
    fn overview(&self) -> bool {
        self.modeling() && self.regions.blocks.len() > 1 && self.detail.is_none()
    }
    fn graph(&self) -> &Network {
        if self.overview() {
            &self.regions
        } else if self.modeling() {
            &self.effects
        } else {
            &self.architecture
        }
    }
    pub fn layer(&self) -> Option<Layer<'_>> {
        (self.mode != Mode::Constellation).then(|| Layer {
            network: self.graph(),
            impact: self.modeling(),
            regional: self.overview(),
            selected: self.selected,
            hovered: self.hovered,
        })
    }
    fn select(&mut self, i: Option<usize>, catalog: &Catalog) {
        if i.is_some() {
            self.expanded = false;
        }
        self.selected = i.filter(|&i| i < self.graph().blocks.len());
        if self.modeling()
            && self.detail.is_some()
            && let Some(i) = self.selected
        {
            let id = self.effects.blocks[i].members[0];
            let region = &catalog.nodes[id].cluster;
            self.detail = self.regions.blocks.iter().position(|b| &b.name == region);
        }
    }
    fn set_mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        if mode == Mode::Effects && self.mode == Mode::Architecture && self.selected.is_some() {
            self.picking = true;
        } else {
            self.selected = None;
        }
        if mode == Mode::Effects && (self.picking || self.seed.is_none()) {
            self.expanded = false;
        }
        self.mode = mode;
    }
    pub fn constellation(&mut self) {
        self.mode = Mode::Constellation;
        self.selected = None;
    }
}

pub fn filters_changed(app: &mut App) {
    let state = &mut app.explorer;
    let graph = &app.snapshot.graph;
    state.hovered = None;
    state.selected = None;
    state.more = 0;
    state.detail = None;
    app.hovered_node = None;
    state.architecture =
        network::architecture_filtered(&graph.catalog, state.lens, &app.finder.filters.mask);
    state
        .architecture
        .mark(&graph.catalog, &app.snapshot.findings, state.overlay);
    if state.seed.is_some() {
        refresh(app);
    }
    app.graph_cache.clear();
}

fn refresh(app: &mut App) {
    let state = &mut app.explorer;
    let c = &app.snapshot.graph.catalog;
    if let Some(seed) = state.seed {
        state.previews = network::previews(c, seed, &state.scenario.parameter, &state.evidence);
        state.effects = network::effects_filtered(
            c,
            seed,
            &state.scenario,
            &state.evidence,
            &app.finder.filters.mask,
        );
        state.effects.mark(c, &app.snapshot.findings, state.overlay);
    }
    let previous = state.regions.blocks.len();
    state.regions = network::affected_regions(c, &state.effects);
    state.regions.mark(c, &app.snapshot.findings, state.overlay);
    let refocus = state.detail.take().is_some()
        || previous == 0
        || (previous == 1) != (state.regions.blocks.len() == 1);
    if state.modeling() && !state.pending && refocus && app.finder.located().is_none() {
        frame_effects(app);
    }
}

fn frame_effects(app: &mut App) {
    let s = &mut app.explorer;
    if s.overview() {
        s.detail = s.selected.take();
    }
    let region = if s.modeling() {
        s.detail
            .or_else(|| (s.regions.blocks.len() == 1).then_some(0))
            .map(|i| &s.regions.blocks[i].name)
    } else {
        s.selected.map(|i| &s.architecture.blocks[i].name)
    };
    let camera = &mut app.camera;
    if let Some(t) = app
        .snapshot
        .graph
        .territories
        .iter()
        .find(|t| Some(&t.name) == region)
    {
        camera.focus_point(t.cx, t.cy, t.cz);
        camera.goal_distance = Some((t.radius * 2.65).clamp(12., crate::camera::FIT_DISTANCE));
    } else {
        camera.goal_target = Some([0.; 3]);
        camera.goal_distance = Some(crate::camera::FIT_DISTANCE);
    }
}

pub fn update(app: &mut App, action: Action) -> Task<Message> {
    if matches!(action, Action::Evidence(id, _) if id != app.explorer.request) {
        return Task::none();
    }
    if matches!(action, Action::MoreEffects) {
        app.explorer.more += 50;
        return Task::none();
    }
    app.explorer.more = 0;
    app.graph_cache.clear();
    app.hovered_node = None;
    let state = &mut app.explorer;
    state.hovered = None;
    match action {
        Action::Mode(mode) => {
            app.finder.dismiss();
            state.set_mode(mode)
        }
        Action::Expand => state.expanded = !state.expanded,
        Action::Focus => frame_effects(app),
        Action::Select(i) => {
            app.finder.clear_pin();
            state.select(i, &app.snapshot.graph.catalog)
        }
        Action::Choose(i) => return choose(app, i),
        Action::PickAnother => {
            state.selected = None;
            state.detail = None;
            state.picking = true;
            state.expanded = false;
        }
        Action::Inspect(i) => {
            let Some(n) = app.snapshot.graph.catalog.nodes.get(i) else {
                return Task::none();
            };
            let line = state
                .effects
                .reason
                .get(&i)
                .and_then(|(_, line)| *line)
                .filter(|_| state.mode == Mode::Effects)
                .or(n.line);
            return app.open_source(n.path.clone(), line, Some(i));
        }
        Action::OpenFindings => return open_findings(app),
        Action::Lens(lens) => {
            state.lens = lens;
            filters_changed(app);
        }
        Action::Overlay(overlay) => {
            state.overlay = overlay;
            for network in [
                &mut state.architecture,
                &mut state.effects,
                &mut state.regions,
            ] {
                network.mark(&app.snapshot.graph.catalog, &app.snapshot.findings, overlay);
            }
            app.graph_cache.clear();
        }
        other => return scenario_update(app, other),
    }
    Task::none()
}

fn scenario_update(app: &mut App, action: Action) -> Task<Message> {
    let state = &mut app.explorer;
    match action {
        Action::Change(change, enable) => {
            if enable {
                state.scenario.changes.insert(change);
            } else {
                state.scenario.changes.remove(&change);
            }
        }
        Action::Parameter(p) => state.scenario.parameter = Some(p),
        Action::Evidence(_, result) => {
            state.pending = false;
            match result {
                Ok(e) => state.evidence = e,
                Err(e) => state.error = Some(e),
            }
        }
        _ => return Task::none(),
    }
    if state.modeling() {
        state.selected = None;
    }
    refresh(app);
    Task::none()
}

fn open_findings(app: &mut App) -> Task<Message> {
    let s = &app.explorer;
    let Some(block) = s.selected.and_then(|id| s.graph().blocks.get(id)) else {
        return Task::none();
    };
    app.finding_scope = Some(crate::FindingScope {
        name: block.name.clone(),
        indices: block.findings.iter().copied().collect(),
    });
    app.change_tab(ViewTab::Pitlord);
    app.pitlord_filter = None;
    app.search_query.clear();
    Task::none()
}

fn choose(app: &mut App, i: usize) -> Task<Message> {
    let c = Arc::clone(&app.snapshot.graph.catalog);
    let Some(n) = c.nodes.get(i) else {
        return Task::none();
    };
    let s = &mut app.explorer;
    s.mode = Mode::Effects;
    s.effects = Network::default();
    s.regions = Network::default();
    s.detail = None;
    s.expanded = false;
    s.seed = Some(i);
    s.selected = None;
    s.picking = false;
    app.finder.clear_pin();
    s.scenario = Scenario::default();
    if !function(n) {
        s.scenario.changes = [Change::Behavior].into();
    }
    s.parameters = c
        .edges
        .iter()
        .filter(|e| e.source == i && e.kind == "defines")
        .map(|e| &c.nodes[e.target])
        .filter(|n| n.kind == "parameter")
        .map(|n| n.name.clone())
        .collect();
    s.parameters.sort();
    s.parameters.dedup();
    s.scenario.parameter = s.parameters.first().cloned();
    s.previews.clear();
    s.evidence = Arc::default();
    s.error = None;
    s.request += 1;
    s.pending = true;
    let request = s.request;
    let repo = app.config.repo.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || Arc::new(crate::usage::evidence(&repo, &c, i)))
                .await
                .map_err(|e| e.to_string())
        },
        move |result| Message::Explore(Action::Evidence(request, result)),
    )
}

pub fn function(n: &GraphNode) -> bool {
    !n.path.starts_with('@')
        && n.path != "external"
        && matches!(
            n.kind.as_str(),
            "function" | "method" | "constructor" | "procedure"
        )
}
fn msg(action: Action) -> Message {
    Message::Explore(action)
}
fn control(label: &str, action: Action, active: bool) -> Element<'static, Message> {
    button(text(label.to_owned()).size(13))
        .padding([7, 10])
        .style(theme::nav_button_style(active))
        .on_press(msg(action))
        .into()
}
fn action_button(label: &str, action: Action) -> Element<'static, Message> {
    button(text(label.to_owned()).size(12))
        .padding([6, 10])
        .style(theme::subtle_button_style)
        .on_press(msg(action))
        .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let s = &app.explorer;
    if app.snapshot.graph.nodes.is_empty() {
        return crate::atlas::map(app);
    }
    let mut toolbar = row![].spacing(6).align_y(Alignment::Center);
    for (m, name) in [
        (Mode::Architecture, "Architecture"),
        (Mode::Constellation, "Constellation"),
        (Mode::Effects, "What if?"),
    ] {
        toolbar = toolbar.push(control(name, Action::Mode(m), s.mode == m));
    }
    if crate::finder::narrow(app) {
        toolbar = toolbar.push(Space::new().width(Length::Fill));
    } else {
        toolbar = toolbar.push(crate::finder::bar(app));
    }
    if app.snapshot.findings_error.is_none() {
        toolbar = toolbar.push(
            pick_list(
                [Overlay::Off, Overlay::Findings, Overlay::Blast],
                Some(s.overlay),
                |o| msg(Action::Overlay(o)),
            )
            .text_size(13)
            .style(theme::dropdown)
            .menu_style(theme::menu)
            .padding([6, 10]),
        );
    } else {
        toolbar = toolbar.push(text("Pitlord unavailable").size(12).style(theme::muted));
    }
    toolbar = toolbar.push(control(
        if s.expanded { "Restore" } else { "Expand" },
        Action::Expand,
        s.expanded,
    ));
    let content = match s.mode {
        Mode::Constellation => crate::atlas::map(app),
        _ => network_view(app),
    };
    crate::finder::surround(app, toolbar.into(), content)
}

fn picker(app: &App) -> Element<'_, Message> {
    let s = &app.explorer;
    let c = &app.snapshot.graph.catalog;
    let scope = s.selected.and_then(|i| s.architecture.blocks.get(i));
    let mut matches: Vec<_> = c
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| {
            function(n)
                && app.finder.filters.allows(*i)
                && scope.is_none_or(|block| block.name == n.cluster)
        })
        .map(|(i, _)| i)
        .collect();
    let rank = |&i: &usize| (std::cmp::Reverse(c.incoming[i].len()), i);
    let count = matches.len();
    if count > 80 {
        matches.select_nth_unstable_by_key(80, rank);
        matches.truncate(80);
    }
    matches.sort_by_key(rank);
    let mut results = Column::new().spacing(5);
    for i in matches {
        let n = &c.nodes[i];
        results = results.push(
            button(
                column![
                    text(&n.name).size(14).style(theme::gold),
                    text(&n.path).size(11).style(theme::muted)
                ]
                .spacing(3),
            )
            .padding(8)
            .style(theme::subtle_button_style)
            .width(Length::Fill)
            .on_press(msg(Action::Choose(i))),
        );
    }
    let mut panel = column![
        text("Choose a function")
            .font(theme::DISPLAY)
            .size(18)
            .style(theme::gold)
    ]
    .spacing(10);
    if let Some(block) = scope {
        panel = panel
            .push(text(&block.name).size(13))
            .push(action_button("Search all regions", Action::Select(None)));
    }
    panel
        .push(
            text("Use Find above to locate any function, then choose Model change.")
                .size(13)
                .style(theme::muted),
        )
        .push(
            text(format!(
                "Showing {} of {}",
                number(count.min(80)),
                quantity(count, "function")
            ))
            .size(12)
            .style(theme::muted),
        )
        .push(scrollable(results.padding(iced::Padding::default().right(12))).height(Length::Fill))
        .into()
}

fn banner(app: &App) -> Element<'_, Message> {
    let s = &app.explorer;
    let data = &app.snapshot.graph;
    if s.modeling() {
        let name = &data.nodes[s.seed.unwrap()].name;
        let info = if s.pending {
            format!("{} Checking call sites…", app.spinner_glyph())
        } else if s.effects.affected == 0 {
            "No dependents · target only".to_owned()
        } else if app.finder.filters.active() {
            format!(
                "{} of {} affected shown",
                number(s.regions.affected),
                number(s.effects.affected)
            )
        } else {
            format!(
                "{} affected  ·  {}",
                number(s.effects.affected),
                quantity(s.regions.blocks.len(), "region")
            )
        };
        let info = if data.truncated {
            format!("Partial · {info}")
        } else {
            info
        };
        return row![
            text(crate::graph_canvas::short(name, 27))
                .width(Length::Fill)
                .size(16)
                .style(theme::gold),
            hint(text(info).size(12).style(theme::muted),
                "Distinct dependents in the loaded graph, up to four hops away. Filters narrow the map. The target stays visible and is excluded from the count."),
            action_button("Change target", Action::PickAnother)
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into();
    }
    let coverage = if data.truncated && app.finder.filters.active() {
        format!(
            "Partial · {} matches",
            number(app.finder.filters.count(data))
        )
    } else if app.finder.filters.active() {
        format!(
            "{} of {} nodes",
            number(app.finder.filters.count(data)),
            number(data.nodes.len())
        )
    } else if data.truncated {
        format!(
            "Partial · {} of {} nodes",
            number(data.nodes.len()),
            number(data.total_nodes)
        )
    } else {
        format!("{} loaded nodes", number(data.nodes.len()))
    };
    row![
        pick_list(
            [Lens::Dependencies, Lens::Calls, Lens::Interstack],
            Some(s.lens),
            |l| msg(Action::Lens(l))
        )
        .text_size(13)
        .style(theme::dropdown)
        .menu_style(theme::menu)
        .padding([6, 10]),
        Space::new().width(Length::Fill),
        hint(text(format!("{}  ·  {}  ·  {coverage}",
            quantity(s.architecture.blocks.len(), "region"),
            quantity(s.architecture.links.len(), "link")
        )).size(12).style(theme::muted),
        "Regions follow the lens and filters. Each direction between two regions counts as one link. The node count includes loaded groups outside this view.")
    ]
    .align_y(Alignment::Center)
    .into()
}

fn network_view(app: &App) -> Element<'_, Message> {
    let s = &app.explorer;
    let mut map = row![
        column![
            container(banner(app)).padding([11, 14]).width(Length::Fill),
            crate::atlas::chart(app),
            crate::atlas::controls(app)
        ]
        .width(Length::Fill)
        .height(Length::Fill)
    ]
    .height(Length::Fill);
    if !s.expanded {
        let pane = if s.mode == Mode::Effects && !s.modeling() {
            picker(app)
        } else {
            let panel = if s.modeling() {
                scenario_panel(app)
            } else {
                architecture_panel(app)
            };
            scrollable(panel.padding(iced::Padding::default().right(12)))
                .height(Length::Fill)
                .into()
        };
        let width = if app.window_size.width < 1100. {
            246.
        } else if s.mode == Mode::Effects {
            325.
        } else {
            270.
        };
        map = map.push(
            container(pane)
                .padding(14)
                .width(width)
                .height(Length::Fill)
                .style(theme::rail_style),
        );
    }
    map.into()
}

fn preview_help(change: Change) -> &'static str {
    match change {
        Change::Count => "Calls and references that depend on the signature.",
        Change::Parameter => {
            "Named arguments and forwarded keywords. Positional calls ignore the parameter name."
        }
        Change::Type => {
            "Supplied arguments and signature references. Verify type compatibility in source."
        }
        Change::Rename => "Calls, imports and references that could need the new name.",
        Change::Returns => "Callers that use a result, even if its shape stays the same.",
        Change::ReturnCount => {
            "Callers that unpack, index or forward results, plus signature references."
        }
        Change::ReturnType => "Callers that use the result, plus signature references.",
        Change::Behavior => "Calls and reads that could observe the change.",
        Change::Remove => "Calls, reads, imports and references that could lose their target.",
    }
}

fn change_options<'a>(s: &'a State, seed: &'a GraphNode) -> Column<'a, Message> {
    let mut panel = column![
        text("Change effects")
            .font(theme::DISPLAY)
            .size(19)
            .style(theme::gold),
        text(&seed.path).size(12).style(theme::muted),
        text("Direct dependents per option")
            .size(13)
            .style(theme::accent),
        text("Same letter = same set. Counts can overlap.")
            .size(12)
            .style(theme::muted)
    ]
    .spacing(8);
    for (change, name) in CHANGES {
        if !function(seed) && !matches!(change, Change::Behavior | Change::Remove) {
            continue;
        }
        let label = if !function(seed) && change == Change::Remove {
            "Remove symbol"
        } else {
            name
        };
        let checked = s.scenario.changes.contains(&change);
        let badge = s
            .previews
            .get(&change)
            .filter(|_| !s.pending)
            .map(|(letter, count)| format!("{letter} · {}", number(*count)))
            .unwrap_or_default();
        panel = panel.push(
            hint_at(row![
                checkbox(checked).label(label)
                    .width(Length::Fill)
                    .size(16)
                    .text_size(13)
                    .spacing(8)
                    .on_toggle(move |enabled| msg(Action::Change(change, enabled))),
                text(badge).size(12).style(if checked { theme::gold } else { theme::muted })
            ]
            .spacing(4)
            .align_y(Alignment::Center),
            format!("{} The count previews this option alone. Shared dependents count once in the estimate.", preview_help(change)),
            iced::widget::tooltip::Position::Left)
        );
        let param_change = change == Change::Parameter
            || (change == Change::Type && !s.scenario.changes.contains(&Change::Parameter));
        if param_change && checked && !s.parameters.is_empty() {
            panel = panel.push(
                pick_list(s.parameters.as_slice(), s.scenario.parameter.clone(), |p| {
                    msg(Action::Parameter(p))
                })
                .padding(6)
                .text_size(12)
                .style(theme::dropdown)
                .menu_style(theme::menu),
            );
        }
    }
    panel
}

fn key(label: &str, color: iced::Color) -> Element<'_, Message> {
    row![
        container(Space::new().width(8).height(8)).style(theme::bar_style(color)),
        text(label).size(12)
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .into()
}

fn effect_split<'a>(label: &str, graph: &Network) -> Element<'a, Message> {
    hint(
        column![
            text(format!("{label} · {}", quantity(graph.affected, "symbol")))
                .size(13)
                .style(theme::gold),
            text(format!(
                "{} direct  ·  {} downstream",
                number(graph.direct),
                number(graph.affected - graph.direct)
            ))
            .size(13)
        ]
        .spacing(3),
        "Direct dependents are one step from the target. Downstream callers are two to four steps away. Each symbol counts once at its nearest step.",
    )
}

fn scenario_panel(app: &App) -> Column<'_, Message> {
    let s = &app.explorer;
    let graph = &s.effects;
    let seed = &app.snapshot.graph.catalog.nodes[s.seed.unwrap()];
    let mut panel = change_options(s, seed);
    if s.pending {
        return panel.push(
            text(format!("{} Checking call sites…", app.spinner_glyph())).style(theme::muted),
        );
    }
    let note = if s.scenario.changes.is_empty() {
        "Select changes to trace their effects."
    } else if network::local_rename(seed, &s.scenario.changes) {
        "Positional calls do not name this parameter. Review its local uses."
    } else if graph.affected == 0 {
        "No matching dependents in this index. Check dynamic callers separately."
    } else if s.scenario.changes.contains(&Change::ReturnCount) {
        "Review unpacking, indexing and forwarding. Some uses may be indirect."
    } else {
        "Possible effects up to four hops. Verify callers marked for review."
    };
    panel = panel.push(art::rule());
    if app.finder.filters.active() {
        panel = panel.push(effect_split("After filters", &s.regions));
    }
    panel = panel
        .push(effect_split("All affected", graph))
        .push(
            row![
                key("Target", app.skin.colors().gold),
                key("Direct", app.skin.colors().error),
                key("Downstream", app.skin.colors().ok)
            ]
            .spacing(12),
        )
        .push(text(note).size(12).style(theme::muted));
    if let Some(error) = &s.error {
        panel = panel.push(text(error).size(12).color(app.skin.colors().error));
    }
    effect_sources(app, panel)
}

fn effect_sources<'a>(app: &'a App, mut panel: Column<'a, Message>) -> Column<'a, Message> {
    let s = &app.explorer;
    let graph = &s.effects;
    let scope = s.detail.map(|i| &s.regions.blocks[i]);
    if let Some(block) = scope {
        panel = panel
            .push(text(&block.name).size(13).style(theme::gold))
            .push(
                button(text("All regions").size(12))
                    .style(theme::subtle_button_style)
                    .on_press(Message::ResetViewport),
            );
    }
    if let Some(i) = s.selected {
        let block = &s.graph().blocks[i];
        let caption = if s.overview() {
            let direct = block.direct;
            let downstream = block.members.len() - direct - usize::from(i == 0);
            format!(
                "{}  ·  {} direct  ·  {} downstream",
                block.name,
                number(direct),
                number(downstream)
            )
        } else {
            format!(
                "{}  ·  {}",
                block.name,
                quantity(block.members.len(), "symbol")
            )
        };
        panel = panel.push(text(caption).style(theme::accent).size(13));
        let mut actions = row![action_button("All effects", Action::Select(None))].spacing(6);
        if s.overview() {
            actions = actions.push(action_button("Zoom in", Action::Focus));
        }
        panel = issues(app, panel.push(actions), i);
    }
    let mut ids: Vec<_> = s
        .graph()
        .blocks
        .iter()
        .enumerate()
        .filter(|(i, _)| s.selected.is_none_or(|k| k == *i))
        .flat_map(|(_, n)| &n.members)
        .filter(|&&id| scope.is_none_or(|r| r.name == app.snapshot.graph.nodes[id].cluster))
        .filter(|&&id| s.selected.is_some() || Some(id) != s.seed)
        .collect();
    ids.sort_by_key(|i| !graph.reason.contains_key(i));
    let limit = 50 + s.more;
    let more = ids.len().saturating_sub(limit);
    for &id in ids.into_iter().take(limit) {
        let (reason, _) = graph
            .reason
            .get(&id)
            .copied()
            .unwrap_or(("Change target", None));
        let uncertain = graph.uncertain.contains(&id);
        let caption = if uncertain {
            format!("{reason} · review")
        } else {
            reason.to_owned()
        };
        panel = panel.push(symbol(
            &app.snapshot.graph.catalog,
            id,
            caption,
            Action::Inspect(id),
        ));
    }
    if more > 0 {
        panel = panel.push(action_button(
            &format!("Show more · {} remaining", number(more)),
            Action::MoreEffects,
        ));
    }
    panel
}

fn symbol(c: &Catalog, i: usize, caption: String, action: Action) -> Element<'_, Message> {
    let n = &c.nodes[i];
    button(
        column![
            text(&n.name).size(13),
            text(&n.path).size(11).style(theme::muted),
            text(caption).size(12).style(theme::accent)
        ]
        .spacing(2),
    )
    .width(Length::Fill)
    .padding(7)
    .style(theme::subtle_button_style)
    .on_press(msg(action))
    .into()
}

fn issues<'a>(app: &'a App, panel: Column<'a, Message>, i: usize) -> Column<'a, Message> {
    let block = &app.explorer.graph().blocks[i];
    if block.findings.is_empty() {
        return panel;
    }
    let label = if block.findings.len() == 1 {
        "Open 1 Pitlord finding".to_owned()
    } else {
        format!("Open {} Pitlord findings", number(block.findings.len()))
    };
    panel.push(action_button(&label, Action::OpenFindings))
}

fn architecture_panel(app: &App) -> Column<'_, Message> {
    let s = &app.explorer;
    let g = &s.architecture;
    if let Some(i) = s.selected {
        return region_panel(app, i);
    }
    let mut panel = Column::new().spacing(9);
    let help = match s.lens {
        Lens::Dependencies => {
            "Arrows show each region’s strongest dependency. Select a region to see its other links."
        }
        Lens::Calls => "Arrows show the most frequent call route from each region.",
        Lens::Interstack => {
            "Arrows connect code to shared configuration, state, protocols and processes."
        }
    };
    panel = panel
        .push(
            text("Architecture")
                .size(19)
                .font(theme::DISPLAY)
                .style(theme::gold),
        )
        .push(text(help).size(13).style(theme::muted))
        .push(text("Choose a region to model a change.").size(13));
    if g.links.is_empty() {
        panel = panel.push(
            text("No cross-region links in this view.")
                .size(12)
                .style(theme::accent),
        );
    }
    if s.overlay != Overlay::Off && app.snapshot.findings_error.is_none() {
        let note = if s.overlay == Overlay::Blast {
            if g.blocks.iter().any(|b| !b.findings.is_empty()) {
                "Rings mark Pitlord blast radius findings."
            } else {
                "No mapped blast radius findings."
            }
        } else {
            "Diamonds count existing findings in the region’s files. Red marks high severity."
        };
        panel = panel.push(text(note).size(12).color(app.skin.colors().warn));
    }
    panel = panel.push(art::rule()).push(row![
        text("REGIONS").size(11).style(theme::gold),
        Space::new().width(Length::Fill),
        text("NODES").size(11).style(theme::muted)
    ]);
    let mut regions: Vec<_> = g.blocks.iter().enumerate().collect();
    regions.sort_by_key(|(_, v)| {
        (
            s.overlay == Overlay::Blast && v.findings.is_empty(),
            v.connections == 0,
            std::cmp::Reverse(v.members.len()),
        )
    });
    for (i, v) in regions.into_iter().take(150) {
        let hue = app
            .snapshot
            .graph
            .territories
            .iter()
            .position(|t| t.name == v.name)
            .unwrap_or(0);
        let swatch = container(Space::new().width(8).height(8)).style(theme::bar_style(
            crate::graph_canvas::constellation(hue, app.skin),
        ));
        panel = panel.push(
            button(
                row![
                    swatch,
                    text(&v.name).width(Length::Fill).size(13),
                    text(number(v.members.len())).size(12).style(theme::muted)
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .style(theme::nav_button_style(false))
            .padding([5, 6])
            .width(Length::Fill)
            .on_press(msg(Action::Select(Some(i)))),
        );
    }
    panel
}

fn region_panel(app: &App, i: usize) -> Column<'_, Message> {
    let g = &app.explorer.architecture;
    let c = &app.snapshot.graph.catalog;
    let mut panel = Column::new().spacing(9);
    let block = &g.blocks[i];
    panel = panel
        .push(text(&block.name).size(18).style(theme::gold))
        .push(
            text(format!(
                "{} · {} across regions",
                quantity(block.members.len(), "node"),
                quantity(block.connections, "edge")
            ))
            .size(12)
            .style(theme::muted),
        )
        .push(
            row![
                action_button("All regions", Action::Select(None)),
                action_button("Zoom in", Action::Focus)
            ]
            .spacing(6),
        );
    if block.members.iter().any(|&j| function(&c.nodes[j])) {
        panel = panel.push(control(
            "What if?  ·  Choose function",
            Action::Mode(Mode::Effects),
            true,
        ));
    }
    panel = issues(app, panel, i).push(art::rule());
    for outgoing in [true, false] {
        let mut links: Vec<_> = g
            .links
            .iter()
            .filter(|&(&(a, b), _)| if outgoing { a == i } else { b == i })
            .collect();
        links.sort_by_key(|(_, l)| std::cmp::Reverse(l.count()));
        if links.is_empty() {
            continue;
        }
        let (caption, color) = if outgoing {
            ("DEPENDS ON", app.skin.colors().gold)
        } else {
            ("USED BY", app.skin.colors().ok)
        };
        panel = panel.push(
            text(if links.len() > 80 {
                format!("{caption} · First 80 of {}", number(links.len()))
            } else {
                caption.to_owned()
            })
            .size(12)
            .color(color),
        );
        for (&(a, b), link) in links.into_iter().take(80) {
            let other = if outgoing { b } else { a };
            let counts = link
                .counts
                .iter()
                .map(|(kind, n)| format!("{kind} × {}", number(*n)))
                .collect::<Vec<_>>()
                .join(" · ");
            panel = panel.push(
                button(
                    column![
                        text(&g.blocks[other].name).size(13).color(color),
                        text(counts).size(12).style(theme::muted)
                    ]
                    .spacing(3),
                )
                .style(theme::subtle_button_style)
                .width(Length::Fill)
                .padding(7)
                .on_press(msg(Action::Select(Some(other)))),
            );
            if !c.nodes[link.example].path.starts_with('@') {
                panel = panel.push(action_button("View source", Action::Inspect(link.example)));
            }
        }
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_evidence_leaves_current_results_and_pagination_alone() {
        let (mut app, _) = App::boot(crate::backend::BackendConfig {
            repo: Default::default(),
            bundle: None,
            output: Default::default(),
        });
        app.explorer.request = 2;
        app.explorer.hovered = Some(1);
        let _ = update(&mut app, Action::MoreEffects);
        let _ = update(&mut app, Action::Evidence(1, Err("obsolete".into())));
        assert_eq!(app.explorer.more, 50);
        assert_eq!(app.explorer.hovered, Some(1));
        assert!(app.explorer.error.is_none());
    }
}
