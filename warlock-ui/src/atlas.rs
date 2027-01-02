use crate::{
    App, Message, art,
    graph_canvas::{GraphCanvas, GraphEvent, constellation, short},
    labels::{hint, number, quantity},
    model::{DisplayToggle, ViewTab},
    network::Overlay,
    theme::{self, DISPLAY},
};
use iced::widget::{
    Canvas, Column, Space, button, column, container, image, row, scrollable, stack, text,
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
    let button = button(text(label).size(13))
        .style(theme::subtle_button_style)
        .padding([7, 11])
        .on_press_maybe(msg);
    match label {
        "‹" => hint(button, "Previous symbol in selection history"),
        "›" => hint(button, "Next symbol in selection history"),
        "Fit" => hint(
            button,
            "Reset the camera. Return from change details to the regional overview.",
        ),
        "-" => hint(button, "Zoom out"),
        "+" => hint(button, "Zoom in"),
        _ => button.into(),
    }
}

fn toolbar(app: &App) -> Element<'_, Message> {
    let mut tools = row![
        text("Select a star to inspect it")
            .size(12)
            .style(theme::muted)
            .width(Length::Fill)
    ]
    .spacing(7)
    .align_y(Alignment::Center);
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
    container(tools).padding([9, 14]).width(Length::Fill).into()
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
    let col = column![toggles];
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
        finder: &app.finder,
        camera: &app.camera,
        display: &app.display,
        cache: &app.graph_cache,
    })
    .width(Length::Fill)
    .height(Length::Fill);
    let mut layers = stack![sky, Element::from(canvas).map(Message::Graph)];
    if let Some(card) = map_hover(app) {
        layers = layers.push(card);
    }
    if app.finder.filters.active() && app.finder.filters.count(&app.snapshot.graph) == 0 {
        let notice = row![
            text("No nodes match these filters").size(13),
            action(
                "Reset filters",
                Some(Message::Find(crate::finder::Action::Filter(
                    crate::filters::Change::Reset
                )))
            )
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        layers = layers.push(
            container(container(notice).padding([6, 10]).style(theme::card_style))
                .center_x(Length::Fill)
                .padding(12),
        );
    }
    if app.snapshot.graph.nodes.is_empty() {
        let (title, hint) = if app.busy {
            (
                format!(
                    "{} Reading the stars{}",
                    app.spinner_glyph(),
                    app.busy_elapsed_suffix()
                ),
                "Loading the repository graph and diagnostics.".to_owned(),
            )
        } else if !app.snapshot.warnings.is_empty() {
            (
                "Map unavailable".to_owned(),
                "Check your toolchain and snapshot in Workspace Status.".to_owned(),
            )
        } else if app.snapshot.publication.is_some() {
            (
                "Empty map".to_owned(),
                "Arcana returned an empty snapshot.".to_owned(),
            )
        } else {
            (
                "No snapshot yet".to_owned(),
                "Scan this repository to reveal its dependencies.".to_owned(),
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

fn region_hover(
    app: &App,
    layer: crate::regions::Layer<'_>,
) -> Option<(Column<'static, Message>, [f32; 3])> {
    let g = &app.snapshot.graph;
    let block = layer.network.blocks.get(layer.hovered?)?;
    let (name, center) = if layer.impact && !layer.regional {
        let n = g.nodes.get(*block.members.first()?)?;
        (
            if block.members.len() == 1 {
                &n.name
            } else {
                &block.name
            },
            [n.x, n.y, n.z],
        )
    } else {
        let t = g.territories.iter().find(|t| t.name == block.name)?;
        (&block.name, [t.cx, t.cy, t.cz])
    };
    let (summary, findings) =
        crate::regions::hover_counts(block, layer.impact, layer.regional, app.explorer.overlay);
    let info = Column::new()
        .push(text(short(name, 42)).size(13).style(theme::gold))
        .push(text(summary).size(13))
        .extend(
            findings
                .map(|label| text(label).size(13).color(app.skin.colors().warn))
                .map(Element::from),
        );
    Some((info, center))
}

fn star_hover(app: &App) -> Option<(Column<'static, Message>, [f32; 3])> {
    let g = &app.snapshot.graph;
    let index = app.hovered_node.filter(|&i| app.finder.filters.allows(i))?;
    let n = g.nodes.get(index)?;
    let location = match n.line {
        Some(line) => format!("{} · line {line}", short(&n.path, 36)),
        None => short(&n.path, 46),
    };
    let mut info = Column::new()
        .push(text(short(&n.name, 42)).size(13).style(theme::gold))
        .push(
            text(format!(
                "{} · {} · {}",
                n.kind,
                n.language,
                quantity(n.degree, "edge")
            ))
            .size(13),
        )
        .push(text(location).size(12).style(theme::muted));
    let overlay = app.explorer.overlay;
    let count = app
        .snapshot
        .findings
        .iter()
        .filter(|f| f.path == n.path && overlay.shows(f))
        .count();
    if count > 0 {
        let unit = if overlay == Overlay::Blast {
            "blast radius finding"
        } else {
            "Pitlord finding"
        };
        info = info.push(
            text(format!("{} in this file", quantity(count, unit)))
                .size(13)
                .color(app.skin.colors().warn),
        );
    }
    Some((info, [n.x, n.y, n.z]))
}

// A separate widget keeps canvas text from painting over the explanation.
fn map_hover(app: &App) -> Option<Element<'_, Message>> {
    let (info, [x, y, z]) = match app.explorer.layer() {
        Some(layer) => region_hover(app, layer)?,
        None => star_hover(app)?,
    };
    let info = info.spacing(3).align_x(Alignment::Center);
    // Projection preserves the vertical half regardless of the panel width.
    let bounds = iced::Rectangle::with_size(app.window_size);
    let projected = app.camera.project(x, y, z, bounds)?;
    let side = if projected.screen.y < bounds.center_y() {
        iced::alignment::Vertical::Bottom
    } else {
        iced::alignment::Vertical::Top
    };
    Some(
        container(
            container(info)
                .padding([8, 14])
                .max_width(350)
                .style(theme::selected_card_style),
        )
        .padding(6)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(side)
        .into(),
    )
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
    let overlay = app.explorer.overlay;
    if overlay != Overlay::Off && app.snapshot.findings_error.is_none() {
        let (key, help) = match overlay {
            Overlay::Blast => (
                "Blast radius",
                "Diamonds mark file-level Pitlord blast radius findings. Red includes high severity.",
            ),
            _ => (
                "Existing findings",
                "Diamonds count existing Pitlord findings in the files represented here. Red means at least one high-severity finding.",
            ),
        };
        bar = bar.push(hint(
            row![
                art::finding_key(),
                text(key).size(12).color(app.skin.colors().warn)
            ]
            .spacing(5)
            .align_y(Alignment::Center),
            help,
        ));
    }
    if app.window_size.width > 1200. || app.explorer.expanded {
        bar = bar.push(Space::new().width(6)).push(
            text("Drag to orbit  ·  Right-drag to pan")
                .size(12)
                .style(theme::muted),
        );
    }
    bar = bar
        .push(Space::new().width(Length::Fill))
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
    let mut list = Column::new().spacing(3);
    let mut shown = 0;
    for (i, t) in g.territories.iter().enumerate() {
        let count = app.finder.filters.members(g, i).len();
        if count == 0 {
            continue;
        }
        shown += count;
        let swatch = container(Space::new().width(9).height(9))
            .style(theme::bar_style(constellation(i, app.skin)));
        let name = text(&t.name).size(13).width(Length::Fill);
        list = list.push(
            button(
                row![
                    swatch,
                    name,
                    text(number(count)).size(12).style(theme::muted)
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
    let count = if app.finder.filters.active() {
        format!(
            "{}{} of {} nodes match",
            if g.truncated { "Partial · " } else { "" },
            number(shown),
            number(g.nodes.len())
        )
    } else if g.truncated {
        format!(
            "Partial · {} of {} nodes",
            number(g.nodes.len()),
            number(g.total_nodes)
        )
    } else {
        format!("{} loaded nodes", number(g.nodes.len()))
    };
    column![
        text("Map overview")
            .font(DISPLAY)
            .size(19)
            .style(theme::gold),
        text(count).size(16),
        hint(text(format!("Full map · {} edges · {} territories",number(g.edges.len()),number(g.territories.len()))).size(12).style(theme::muted),
            "All loaded relationships and path groups, before filters. Zooming changes the number drawn."),
        art::rule(),
        text("TERRITORIES · NODE COUNTS").size(12).style(theme::gold),
        text("Choose a region to focus the map or select a star to inspect it.")
            .size(13)
            .style(theme::muted),
        list
    ]
    .spacing(10)
    .width(Length::Fill)
    .into()
}
