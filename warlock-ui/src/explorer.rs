//! Map controls, scenario selection and relationship evidence.
use crate::{
    App, Message, art,
    catalog::Catalog,
    diagram::{self, Diagram},
    model::{GraphNode, ViewTab},
    network::{self, CHANGES, Change, Lens, Network, Overlay, Scenario},
    theme,
    usage::Evidence,
};
use iced::widget::{
    Canvas, Column, Space, button, checkbox, column, container, image, pick_list, row, scrollable,
    stack, text, text_input,
};
use iced::{Alignment, ContentFit, Element, Length, Task};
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
    Search(String),
    Choose(usize),
    PickAnother,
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
    lens: Lens,
    architecture: Network,
    effects: Network,
    selected: Option<usize>,
    seed: Option<usize>,
    picking: bool,
    scenario: Scenario,
    parameters: Vec<String>,
    previews: std::collections::BTreeMap<Change, (char, usize)>,
    query: String,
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
    fn graph(&self) -> &Network {
        if self.mode == Mode::Effects {
            &self.effects
        } else {
            &self.architecture
        }
    }
    pub fn constellation(&mut self) {
        self.mode = Mode::Constellation;
        self.selected = None;
    }
}

fn refresh(app: &mut App) {
    let state = &mut app.explorer;
    let c = &app.snapshot.graph.catalog;
    if let Some(seed) = state.seed {
        state.previews = network::previews(c, seed, &state.scenario.parameter, &state.evidence);
        state.effects = network::effects(c, seed, &state.scenario, &state.evidence);
        state.effects.mark(c, &app.snapshot.findings, state.overlay);
    }
    state.selected = None;
}

pub fn update(app: &mut App, action: Action) -> Task<Message> {
    let state = &mut app.explorer;
    match action {
        Action::Mode(mode) => {
            state.mode = mode;
            state.selected = None;
            state.query.clear();
        }
        Action::Select(i) => {
            state.selected = i;
            state.query.clear();
        }
        Action::Search(q) => state.query = q,
        Action::Choose(i) => return choose(app, i),
        Action::PickAnother => {
            state.picking = true;
            state.query.clear();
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
            return app.open_source(
                n.path.clone(),
                line,
                app.snapshot.graph.id_to_index.get(&n.id).copied(),
            );
        }
        Action::OpenFindings => return open_findings(app),
        Action::Lens(lens) => {
            state.lens = lens;
            state.architecture = network::architecture(&app.snapshot.graph.catalog, lens);
            state.architecture.mark(
                &app.snapshot.graph.catalog,
                &app.snapshot.findings,
                state.overlay,
            );
            state.selected = None;
        }
        Action::Overlay(overlay) => {
            state.overlay = overlay;
            for network in [&mut state.architecture, &mut state.effects] {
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
        Action::Evidence(id, result) if id == state.request => {
            state.pending = false;
            match result {
                Ok(e) => state.evidence = e,
                Err(e) => state.error = Some(e),
            }
        }
        _ => return Task::none(),
    }
    refresh(app);
    Task::none()
}

fn open_findings(app: &mut App) -> Task<Message> {
    let s = &app.explorer;
    let Some(block) = s.selected.and_then(|id| s.graph().blocks.get(id)) else {
        return Task::none();
    };
    app.finding_scope = Some(block.findings.iter().copied().collect());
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
    s.seed = Some(i);
    s.selected = None;
    s.picking = false;
    s.query.clear();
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

fn function(n: &GraphNode) -> bool {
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
    toolbar = toolbar.push(Space::with_width(Length::Fill));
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
    let content = match s.mode {
        Mode::Constellation => crate::atlas::map(app),
        Mode::Effects if s.picking || s.seed.is_none() => picker(app),
        _ => network_view(app),
    };
    column![
        container(toolbar)
            .padding([8, 14])
            .style(theme::rail_style)
            .width(Length::Fill),
        content
    ]
    .height(Length::Fill)
    .into()
}

fn picker(app: &App) -> Element<'_, Message> {
    let s = &app.explorer;
    let c = &app.snapshot.graph.catalog;
    let mut results = Column::new().spacing(5);
    let needle = s.query.trim().to_lowercase();
    let mut matches: Vec<_> = c
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            function(n)
                && (needle.is_empty()
                    || n.name.to_lowercase().contains(&needle)
                    || n.path.to_lowercase().contains(&needle))
        })
        .collect();
    matches.sort_by_key(|(i, n)| {
        (
            !n.name.eq_ignore_ascii_case(&needle),
            std::cmp::Reverse(c.incoming[*i].len()),
        )
    });
    for (i, n) in matches.iter().take(80) {
        results = results.push(
            button(
                row![
                    text(&n.name).size(14).width(Length::FillPortion(3)),
                    text(&n.path)
                        .size(12)
                        .width(Length::FillPortion(5))
                        .style(theme::muted),
                    text("Select").size(12).style(theme::gold)
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(10)
            .style(theme::subtle_button_style)
            .width(Length::Fill)
            .on_press(msg(Action::Choose(*i))),
        );
    }
    let count = format!(
        "Showing {} of {} matching functions and methods",
        matches.len().min(80),
        matches.len()
    );
    container(
        column![
            text("Choose a function")
                .font(theme::DISPLAY)
                .size(21)
                .style(theme::gold),
            text_input("Search by function, method or file path…", &s.query)
                .on_input(|q| msg(Action::Search(q)))
                .padding(10)
                .style(theme::search_input_style)
                .size(14),
            text(count).size(13).style(theme::muted),
            scrollable(results.padding(iced::Padding::default().right(14))).height(Length::Fill)
        ]
        .spacing(12),
    )
    .padding(18)
    .height(Length::Fill)
    .into()
}

fn network_view(app: &App) -> Element<'_, Message> {
    let s = &app.explorer;
    let g = s.graph();
    let impact = s.mode == Mode::Effects;
    let width = if impact && app.window_size.width >= 1100. {
        325.
    } else if app.window_size.width >= 1100. {
        282.
    } else {
        246.
    };
    let columns = if app.window_size.width >= 1040. { 3 } else { 2 };
    let rows = diagram::rows(g, impact, columns);
    let shown = rows.iter().map(|(_, v)| v.len()).sum::<usize>();
    let d = Diagram {
        graph: g,
        catalog: &app.snapshot.graph.catalog,
        impact,
        selected: s.selected,
        skin: app.skin,
        findings: &app.snapshot.findings,
        overlay: s.overlay,
        rows,
    };
    let panel = if impact {
        scenario_panel(app)
    } else {
        architecture_panel(app)
    };
    let chart: Element<'_, Message> = if impact && s.pending {
        container(text("Checking call sites…").style(theme::gold))
            .center(Length::Fill)
            .into()
    } else if shown == 0 {
        container(text("No indexed relationships in this view.").style(theme::muted))
            .center(Length::Fill)
            .into()
    } else {
        let height = d.height().max(app.window_size.height - 265.);
        let graph: Element<'_, Action> = Canvas::new(d).width(Length::Fill).height(height).into();
        scrollable(graph.map(msg))
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    };
    let sky = image(art::SKY.clone())
        .content_fit(ContentFit::Fill)
        .height(Length::Fill)
        .width(Length::Fill)
        .opacity(if app.skin == theme::Skin::Parchment {
            0.05
        } else {
            0.70_f32
        });
    let banner: Element<'_, Message> = if impact {
        let name = &app.snapshot.graph.catalog.nodes[s.seed.unwrap()].name;
        row![
            text(name).width(Length::Fill).size(16).style(theme::gold),
            action_button("Change target", Action::PickAnother)
        ]
        .align_y(Alignment::Center)
        .into()
    } else {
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
            Space::with_width(Length::Fill),
            text(format!("{} connections", g.links.len()))
                .size(12)
                .style(theme::muted)
        ]
        .align_y(Alignment::Center)
        .into()
    };
    let data = &app.snapshot.graph;
    let coverage = if data.total_nodes > data.catalog.nodes.len() {
        format!(
            "Partial · {} of {} indexed nodes",
            data.catalog.nodes.len(),
            data.total_nodes
        )
    } else {
        format!("{} indexed nodes", data.catalog.nodes.len())
    };
    let hint = if impact {
        "Arrows point to dependents"
    } else {
        "Arrows point to dependencies"
    };
    let footer = if shown >= 30 && shown < g.blocks.len() {
        format!("30 groups · {coverage}")
    } else {
        coverage
    };
    row![
        column![
            container(banner).padding([10, 15]).width(Length::Fill),
            stack![sky, chart],
            container(row![
                text(hint).size(12).style(theme::accent),
                Space::with_width(Length::Fill),
                text(footer).size(12).style(theme::muted)
            ])
            .padding([10, 14])
            .width(Length::Fill)
        ]
        .width(Length::Fill)
        .height(Length::Fill),
        container(
            scrollable(panel.padding(iced::Padding::default().right(12))).height(Length::Fill)
        )
        .width(width)
        .padding(14)
        .height(Length::Fill)
        .style(theme::rail_style)
    ]
    .height(Length::Fill)
    .into()
}

fn change_options<'a>(s: &'a State, seed: &'a GraphNode) -> Column<'a, Message> {
    let mut panel = column![
        text("Change effects")
            .font(theme::DISPLAY)
            .size(19)
            .style(theme::gold),
        text(&seed.path).size(12).style(theme::muted),
        text("Same letter = same direct dependents")
            .size(11)
            .style(theme::accent)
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
            .map(|(letter, count)| format!("{letter} · {count}"))
            .unwrap_or_default();
        panel = panel.push(
            row![
                checkbox(label, checked)
                    .width(Length::Fill)
                    .size(16)
                    .text_size(13)
                    .spacing(8)
                    .on_toggle(move |enabled| msg(Action::Change(change, enabled))),
                text(badge)
                    .size(12)
                    .style(if checked { theme::gold } else { theme::muted })
            ]
            .spacing(4)
            .align_y(Alignment::Center),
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

fn scenario_panel(app: &App) -> Column<'_, Message> {
    let s = &app.explorer;
    let graph = &s.effects;
    let seed = &app.snapshot.graph.catalog.nodes[s.seed.unwrap()];
    let mut panel = change_options(s, seed);
    if s.pending {
        return panel;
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
    panel = panel
        .push(art::rule())
        .push(
            text(format!(
                "{} direct  ·  {} downstream",
                graph.direct,
                graph.affected - graph.direct
            ))
            .size(14)
            .style(theme::gold),
        )
        .push(text(note).size(12).style(theme::muted));
    if let Some(error) = &s.error {
        panel = panel.push(text(error).size(12).color(app.skin.colors().error));
    }
    if let Some(i) = s.selected {
        panel = panel.push(action_button("All effects", Action::Select(None)));
        panel = issues(app, panel, i);
    }
    let mut ids: Vec<_> = graph
        .blocks
        .iter()
        .enumerate()
        .filter(|(i, _)| s.selected.map_or(*i != 0, |k| k == *i))
        .flat_map(|(_, n)| &n.members)
        .collect();
    ids.sort_by_key(|i| !graph.reason.contains_key(i));
    for &id in ids.into_iter().take(50) {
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
    let label = format!("Open {} Pitlord findings", block.findings.len());
    panel.push(action_button(&label, Action::OpenFindings))
}

fn architecture_panel(app: &App) -> Column<'_, Message> {
    let s = &app.explorer;
    let g = &s.architecture;
    let c = &app.snapshot.graph.catalog;
    let mut panel = Column::new().spacing(9);
    if let Some(index) = s.selected {
        let block = &g.blocks[index];
        panel = panel
            .push(text(&block.name).size(18).style(theme::gold))
            .push(action_button("All components", Action::Select(None)));
        panel = issues(app, panel, index);
        for (&(a, b), link) in &g.links {
            if a != index && b != index {
                continue;
            }
            panel = panel
                .push(
                    text(format!("{}  >  {}", g.blocks[a].name, g.blocks[b].name))
                        .size(13)
                        .style(theme::accent),
                )
                .push(
                    text(
                        link.counts
                            .iter()
                            .map(|(k, n)| format!("{n} {k}"))
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                    .size(12)
                    .style(theme::muted),
                );
            if !c.nodes[link.example].path.starts_with('@') {
                panel = panel.push(action_button("View source", Action::Inspect(link.example)));
            }
        }
        panel = panel
            .push(art::rule())
            .push(
                text("Select a function to model a change.")
                    .size(12)
                    .style(theme::muted),
            )
            .push(
                text_input("Find a function…", &s.query)
                    .on_input(|q| msg(Action::Search(q)))
                    .padding(7)
                    .size(13)
                    .style(theme::search_input_style),
            );
        let filter = s.query.to_lowercase();
        let mut members: Vec<_> = block
            .members
            .iter()
            .copied()
            .filter(|&id| {
                let n = &c.nodes[id];
                function(n) && (filter.is_empty() || n.name.to_lowercase().contains(&filter))
            })
            .collect();
        members.sort_by_key(|&id| std::cmp::Reverse(c.incoming[id].len()));
        for id in members.into_iter().take(24) {
            panel = panel.push(symbol(c, id, "What if?".to_owned(), Action::Choose(id)));
        }
    } else {
        let help = match s.lens {
            Lens::Dependencies => {
                "Arrows follow calls, imports, dependencies, references and inheritance between components."
            }
            Lens::Calls => "Only observed and resolved calls between components are shown.",
            Lens::Interstack => {
                "Arrows connect code with shared configuration, state, protocols and processes."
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
            .push(text("Select a component to inspect its links or choose a function.").size(13));
        if s.overlay != Overlay::Off && app.snapshot.findings_error.is_none() {
            panel = panel.push(
                text("Pitlord badges count file findings. Red includes high severity.")
                    .size(12)
                    .color(app.skin.colors().warn),
            );
        }
        panel = panel
            .push(art::rule())
            .push(text("DIRECTED LINKS").size(11).style(theme::gold));
        let mut links: Vec<_> = g.links.iter().collect();
        links.sort_by_key(|(_, link)| std::cmp::Reverse(link.count()));
        for (&(a, b), link) in links.into_iter().take(60) {
            let name = format!("{}  >  {}", g.blocks[a].name, g.blocks[b].name);
            panel = panel.push(
                button(
                    row![
                        text(name).size(12).width(Length::Fill),
                        text(link.count().to_string()).size(12).style(theme::accent)
                    ]
                    .spacing(4),
                )
                .style(theme::subtle_button_style)
                .padding([7, 8])
                .width(Length::Fill)
                .on_press(msg(Action::Select(Some(a)))),
            );
        }
    }
    panel
}
