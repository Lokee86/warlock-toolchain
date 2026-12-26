use crate::{
    App, Message, art,
    graph_canvas::{GraphCanvas, GraphEvent, constellation},
    model::{DisplayToggle, ViewTab},
    theme::{self, DISPLAY},
};
use iced::widget::{
    Canvas, Column, Space, button, column, container, image, pick_list, row, scrollable, stack,
    text, text_input,
};
use iced::{Alignment, ContentFit, Element, Length};

pub fn map(app: &App) -> Element<'_, Message> {
    if app.snapshot.graph.nodes.is_empty() {
        return chart(app);
    }
    let mut pane = column![toolbar(app)];
    if app.show_options {
        pane = pane.push(options(app));
    }
    let mut pair = row![
        pane.push(chart(app))
            .push(controls(app))
            .width(Length::Fill)
            .height(Length::Fill)
    ];
    if app.show_inspector && !app.explorer.expanded && !app.snapshot.graph.nodes.is_empty() {
        pair = pair.push(inspector(app));
    }
    pair.width(Length::Fill).height(Length::Fill).into()
}

fn action<'a>(label: &'a str, msg: Option<Message>) -> Element<'a, Message> {
    button(text(label).size(13))
        .style(theme::subtle_button_style)
        .padding([7, 11])
        .on_press_maybe(msg)
        .into()
}

fn toolbar(app: &App) -> Element<'_, Message> {
    let input = text_input("Find a symbol or path…", &app.search_query)
        .on_input(Message::SearchChanged)
        .padding(9)
        .size(14)
        .style(theme::search_input_style);
    let mut tools = row![input].spacing(7).align_y(Alignment::Center);
    if !app.search_query.is_empty() {
        tools = tools.push(action("Clear", Some(Message::SearchChanged(String::new()))));
    }
    if app.window_size.width >= 1020. || !app.show_inspector {
        tools = tools.push(language_picker(app));
    }
    let detail = if app.show_inspector {
        "Hide panel"
    } else {
        "Inspector"
    };
    tools = tools.push(action(
        if app.show_options { "Done" } else { "Display" },
        Some(Message::ToggleOptions),
    ));
    if !app.explorer.expanded {
        tools = tools.push(action(detail, Some(Message::ToggleInspector)));
    }
    container(tools)
        .padding([12, 14])
        .width(Length::Fill)
        .into()
}

fn language_picker(app: &App) -> Element<'_, Message> {
    const ALL: &str = "All languages";
    let choices = std::iter::once(ALL.to_string())
        .chain(app.snapshot.graph.languages.keys().cloned())
        .collect::<Vec<_>>();
    pick_list(
        choices,
        Some(
            app.display
                .language_filter
                .clone()
                .unwrap_or_else(|| ALL.to_owned()),
        ),
        |lang| Message::SetLanguageFilter((lang != ALL).then_some(lang)),
    )
    .text_size(13)
    .style(theme::dropdown)
    .menu_style(theme::menu)
    .padding([7, 10])
    .into()
}

fn options(app: &App) -> Element<'_, Message> {
    let d = &app.display;
    let mut toggles = iced::widget::Row::new().spacing(3);
    for (toggle, name, active) in [
        (DisplayToggle::Bloom, "Glow", d.show_bloom),
        (DisplayToggle::Territories, "Regions", d.show_territories),
        (DisplayToggle::Edges, "Edges", d.show_edges),
        (DisplayToggle::Labels, "Labels", d.show_labels),
        (DisplayToggle::Isolate, "Isolate", d.isolate_neighborhood),
    ] {
        toggles = toggles.push(
            button(text(name).size(12))
                .style(theme::nav_button_style(active))
                .padding([5, 7])
                .on_press(Message::ToggleDisplay(toggle)),
        );
    }
    let mut col = column![toggles].spacing(6);
    if app.window_size.width < 1020. && app.show_inspector {
        col = col.push(language_picker(app));
    }
    container(col).padding([5, 10]).into()
}

pub(crate) fn chart(app: &App) -> Element<'_, Message> {
    let sky = image(art::SKY.clone())
        .content_fit(ContentFit::Fill)
        .width(Length::Fill)
        .height(Length::Fill);
    let canvas = Canvas::new(GraphCanvas {
        layer: app.explorer.layer(),
        graph: &app.snapshot.graph,
        overlay: app.explorer.overlay,
        findings: &app.snapshot.findings,
        skin: app.skin,
        selected: app.selected_node,
        hovered: app.hovered_node,
        impacted: &app.impact.impacted_ids,
        traced: &app.traced_path,
        search_query: &app.search_query,
        camera: &app.camera,
        display: &app.display,
        cache: &app.graph_cache,
    })
    .width(Length::Fill)
    .height(Length::Fill);
    let mut layers = stack![sky, Element::from(canvas).map(Message::Graph)];
    if app.snapshot.graph.nodes.is_empty() {
        let (title, hint) = if app.busy {
            (
                "Reading the stars",
                "Loading the repository graph and diagnostics.",
            )
        } else if !app.snapshot.warnings.is_empty() {
            (
                "Map unavailable",
                "Check your toolchain and snapshot in Workspace Status.",
            )
        } else if app.snapshot.snapshot_dir.is_some() {
            ("Empty map", "Arcana returned an empty snapshot.")
        } else {
            (
                "No snapshot yet",
                "Sync this repository to reveal its dependencies.",
            )
        };
        let mut content = column![
            art::rule(),
            text(title).size(24).font(DISPLAY).style(theme::gold),
            text(hint)
                .size(14)
                .align_x(Alignment::Center)
                .style(theme::muted)
        ]
        .spacing(13)
        .align_x(Alignment::Center);
        if !app.busy {
            content = content.push(action(
                "Workspace status",
                Some(Message::SelectTab(ViewTab::Status)),
            ));
        }
        layers = layers.push(
            container(
                container(content)
                    .style(theme::card_style)
                    .padding(24)
                    .max_width(355),
            )
            .center(Length::Fill),
        );
    }
    layers.into()
}

pub(crate) fn controls(app: &App) -> Element<'_, Message> {
    let orbit = button(text("Orbit").size(13))
        .style(theme::nav_button_style(app.display.auto_rotate))
        .padding([7, 10])
        .on_press(Message::ToggleDisplay(DisplayToggle::Orbit));
    let mut bar = row![].spacing(6).align_y(Alignment::Center);
    if app.explorer.mode == crate::explorer::Mode::Constellation {
        bar = bar
            .push(action(
                "‹",
                (app.history_pos > 0).then_some(Message::HistoryBack),
            ))
            .push(action(
                "›",
                (app.history_pos + 1 < app.history.len()).then_some(Message::HistoryForward),
            ));
    }
    if app.window_size.width > 1120. || !app.show_inspector {
        bar = bar.push(
            text("Drag to orbit  ·  Right-drag to pan")
                .size(12)
                .style(theme::muted),
        );
    }
    bar = bar
        .push(Space::with_width(Length::Fill))
        .push(orbit)
        .push(action(
            "-",
            Some(Message::Graph(GraphEvent::Zoom(1. / 1.25))),
        ))
        .push(action("Fit", Some(Message::ResetViewport)))
        .push(action("+", Some(Message::Graph(GraphEvent::Zoom(1.25)))));
    container(bar).padding([10, 12]).width(Length::Fill).into()
}

fn inspector(app: &App) -> Element<'_, Message> {
    let pane = match app
        .selected_node
        .and_then(|i| app.snapshot.graph.nodes.get(i))
    {
        Some(node) => crate::views::render_node_details(app, node),
        None => overview(app),
    };
    let width = if app.window_size.width >= 1020. {
        260.
    } else {
        220.
    };
    container(
        scrollable(
            container(pane)
                .padding(iced::Padding::new(0.).right(12))
                .width(Length::Fill),
        )
        .height(Length::Fill),
    )
    .style(theme::rail_style)
    .width(width)
    .height(Length::Fill)
    .padding([17, 14])
    .into()
}

fn overview(app: &App) -> Element<'_, Message> {
    let g = &app.snapshot.graph;
    let q = app.search_query.trim().to_lowercase();
    let filter = app.display.language_filter.as_ref();
    let mut list = Column::new().spacing(3);
    let mut shown = 0;
    for (i, t) in g.territories.iter().enumerate() {
        let count = if q.is_empty() && filter.is_none() {
            t.count
        } else {
            t.members
                .iter()
                .map(|&i| &g.nodes[i])
                .filter(|n| {
                    filter.is_none_or(|l| l == &n.language)
                        && (n.name.to_lowercase().contains(&q)
                            || n.path.to_lowercase().contains(&q))
                })
                .count()
        };
        if count == 0 {
            continue;
        }
        shown += count;
        let swatch =
            container(Space::new(9, 9)).style(theme::bar_style(constellation(i, app.skin)));
        let name = text(&t.name).size(13).width(Length::Fill);
        list = list.push(
            button(
                row![
                    swatch,
                    name,
                    text(count.to_string()).size(12).style(theme::muted)
                ]
                .align_y(Alignment::Center)
                .spacing(10),
            )
            .width(Length::Fill)
            .padding([6, 8])
            .style(theme::nav_button_style(false))
            .on_press(Message::FocusTerritory(t.name.clone())),
        );
    }
    if shown == 0 {
        list = list.push(
            text("No matches. Try a wider filter.")
                .size(13)
                .style(theme::muted),
        );
    }
    let count = if !q.is_empty() || filter.is_some() {
        format!("{shown} matches in {} nodes", g.nodes.len())
    } else if g.truncated {
        format!("{} of {} nodes", g.nodes.len(), g.total_nodes)
    } else {
        format!("{} nodes", g.nodes.len())
    };
    column![
        text("Map overview")
            .font(DISPLAY)
            .size(19)
            .style(theme::gold),
        text(count).size(16),
        text(format!(
            "{} map edges  ·  {} territories",
            g.edges.len(),
            g.territories.len()
        ))
        .size(12)
        .style(theme::muted),
        art::rule(),
        text("TERRITORIES").size(12).style(theme::gold),
        text("Choose a region to focus the map or select a star to inspect it.")
            .size(13)
            .style(theme::muted),
        list
    ]
    .spacing(10)
    .width(Length::Fill)
    .into()
}
