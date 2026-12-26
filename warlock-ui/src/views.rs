use iced::widget::{
    Canvas, Column, Row, Space, button, column, container, horizontal_rule, row, scrollable, text,
    text_input,
};
use iced::{Alignment, Element, Length};

use crate::App;
use crate::Message;
use crate::graph_canvas::GraphCanvas;
use crate::model::{DisplayToggle, GraphNode, ViewTab};
use crate::theme::{
    ACCENT_LIGHT, SEVERITY_HIGH, STATUS_OK, TEXT_MUTED, TEXT_PRIMARY, card_style, language_color,
    nav_button_style, primary_button_style, rail_style, search_input_style, selected_card_style,
    severity_color, subtle_button_style,
};

pub fn render_app(app: &App) -> Element<'_, Message> {
    let rail = render_rail(app);
    let body = match app.active_tab {
        ViewTab::Graph => render_graph_view(app),
        ViewTab::Pitlord => render_pitlord_view(app),
        ViewTab::Archivist => render_archivist_view(app),
        ViewTab::Status => render_status_view(app),
    };
    row![rail, body]
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
}

fn render_rail(app: &App) -> Element<'_, Message> {
    let repo_name = app
        .config
        .repo
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repository");
    let header = column![
        text("WARLOCK").size(12).color(ACCENT_LIGHT),
        text(repo_name).size(18).color(TEXT_PRIMARY),
        text(app.config.repo.display().to_string())
            .size(11)
            .color(TEXT_MUTED),
    ]
    .spacing(3);

    let nav = column![
        nav_item(
            &format!("Graph ({})", app.snapshot.graph.nodes.len()),
            ViewTab::Graph,
            app.active_tab
        ),
        nav_item(
            &format!("Pitlord ({})", app.snapshot.findings.len()),
            ViewTab::Pitlord,
            app.active_tab
        ),
        nav_item(
            &format!("Archivist ({})", app.snapshot.docs.len()),
            ViewTab::Archivist,
            app.active_tab
        ),
        nav_item("Status & Doctor", ViewTab::Status, app.active_tab),
    ]
    .spacing(6);

    let sync_label = if app.busy {
        "Syncing..."
    } else {
        "Sync Repository"
    };
    let mut sync_btn = button(text(sync_label).size(13))
        .style(primary_button_style)
        .padding([8, 12])
        .width(Length::Fill);
    if !app.busy {
        sync_btn = sync_btn.on_press(Message::SyncRequested);
    }

    let reset_btn = button(text("Reset Graph View").size(12))
        .style(subtle_button_style)
        .padding([7, 10])
        .width(Length::Fill)
        .on_press(Message::ResetViewport);

    let stats = container(
        column![
            text("SNAPSHOT").size(10).color(ACCENT_LIGHT),
            text(format!(
                "{} nodes · {} edges",
                app.snapshot.graph.total_nodes, app.snapshot.graph.total_edges
            ))
            .size(12)
            .color(TEXT_PRIMARY),
            text(app.status_message.as_str()).size(11).color(TEXT_MUTED),
        ]
        .spacing(4),
    )
    .style(card_style)
    .padding(10)
    .width(Length::Fill);

    container(
        column![
            header,
            horizontal_rule(1),
            nav,
            Space::with_height(Length::Fill),
            stats,
            sync_btn,
            reset_btn,
        ]
        .spacing(12)
        .height(Length::Fill),
    )
    .style(rail_style)
    .padding(16)
    .width(Length::Fixed(250.0))
    .height(Length::Fill)
    .into()
}

fn nav_item<'a>(label: &str, tab: ViewTab, active: ViewTab) -> Element<'a, Message> {
    button(text(label.to_owned()).size(13))
        .style(nav_button_style(tab == active))
        .padding([8, 10])
        .width(Length::Fill)
        .on_press(Message::SelectTab(tab))
        .into()
}

fn chip<'a>(label: &str, active: bool, message: Message) -> Element<'a, Message> {
    button(text(label.to_owned()).size(11))
        .style(nav_button_style(active))
        .padding([5, 9])
        .on_press(message)
        .into()
}

fn render_graph_view(app: &App) -> Element<'_, Message> {
    let search = text_input("Filter nodes by name or path...", &app.search_query)
        .on_input(Message::SearchChanged)
        .style(search_input_style)
        .padding(8)
        .size(13);

    let toolbar = row![
        search,
        button(text("Refresh").size(12))
            .style(subtle_button_style)
            .padding([8, 12])
            .on_press(Message::RefreshRequested),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let toggles = row![
        chip(
            "Orbit",
            app.display.auto_rotate,
            Message::ToggleDisplay(DisplayToggle::Orbit)
        ),
        chip(
            "Bloom",
            app.display.show_bloom,
            Message::ToggleDisplay(DisplayToggle::Bloom)
        ),
        chip(
            "Territories",
            app.display.show_territories,
            Message::ToggleDisplay(DisplayToggle::Territories)
        ),
        chip(
            "Edges",
            app.display.show_edges,
            Message::ToggleDisplay(DisplayToggle::Edges)
        ),
        chip(
            "Labels",
            app.display.show_labels,
            Message::ToggleDisplay(DisplayToggle::Labels)
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut language_chips = row![chip(
        "All",
        app.display.language_filter.is_none(),
        Message::SetLanguageFilter(None)
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    for language in app.snapshot.graph.languages.keys() {
        let active = app.display.language_filter.as_deref() == Some(language.as_str());
        language_chips = language_chips.push(chip(
            language,
            active,
            Message::SetLanguageFilter(Some(language.clone())),
        ));
    }

    let canvas_widget = Canvas::new(GraphCanvas {
        graph: &app.snapshot.graph,
        selected: app.selected_node,
        hovered: app.hovered_node,
        impacted: &app.impact.impacted_ids,
        search_query: &app.search_query,
        camera: &app.camera,
        display: &app.display,
        anim_time: app.anim_time,
        cache: &app.graph_cache,
    })
    .width(Length::Fill)
    .height(Length::Fill);

    let graph_pane = column![
        container(toolbar).padding([12, 14]),
        container(
            row![
                toggles,
                text("·").size(11).color(TEXT_MUTED),
                language_chips
            ]
            .spacing(10)
            .align_y(Alignment::Center)
        )
        .padding([0, 14])
        .width(Length::Fill),
        Element::from(canvas_widget).map(Message::Graph),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let inspector = render_inspector(app);
    row![graph_pane, inspector]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn render_inspector(app: &App) -> Element<'_, Message> {
    let content: Element<'_, Message> = match app.selected_node.and_then(|i| app.snapshot.graph.nodes.get(i)) {
        Some(node) => render_node_details(app, node),
        None => column![
            text("INSPECTOR").size(11).color(ACCENT_LIGHT),
            text("Click any node on the canvas to inspect its metadata, Arcana blast radius, and Pitlord findings.")
                .size(12)
                .color(TEXT_MUTED),
        ]
        .spacing(8)
        .into(),
    };

    container(scrollable(content))
        .style(rail_style)
        .padding(14)
        .width(Length::Fixed(300.0))
        .height(Length::Fill)
        .into()
}

fn render_node_details<'a>(app: &'a App, node: &'a GraphNode) -> Element<'a, Message> {
    let mut details = Column::new().spacing(10);
    details = details.push(
        container(
            column![
                text(node.kind.to_uppercase()).size(10).color(ACCENT_LIGHT),
                text(&node.name).size(16).color(TEXT_PRIMARY),
                text(&node.path).size(11).color(TEXT_MUTED),
                row![
                    text(&node.language)
                        .size(11)
                        .color(language_color(&node.language)),
                    Space::with_width(Length::Fixed(10.0)),
                    text(
                        node.line
                            .map(|l| format!("line {l}"))
                            .unwrap_or_else(|| "file".to_owned())
                    )
                    .size(11)
                    .color(TEXT_MUTED),
                ],
            ]
            .spacing(4),
        )
        .style(selected_card_style)
        .padding(10)
        .width(Length::Fill),
    );

    let impact_header = format!("BLAST RADIUS ({})", app.impact.impacted_items.len());
    let mut impact_col = Column::new()
        .spacing(5)
        .push(text(impact_header).size(10).color(ACCENT_LIGHT));
    if app.impact.impacted_items.is_empty() {
        impact_col = impact_col.push(
            text("No downstream dependents reported.")
                .size(11)
                .color(TEXT_MUTED),
        );
    } else {
        for item in app.impact.impacted_items.iter().take(24) {
            let label = format!("d{} · {}", item.depth, item.name);
            impact_col = impact_col.push(
                button(
                    column![
                        text(label).size(12).color(TEXT_PRIMARY),
                        text(&item.path).size(10).color(TEXT_MUTED),
                    ]
                    .spacing(1),
                )
                .style(subtle_button_style)
                .padding([5, 8])
                .width(Length::Fill)
                .on_press(Message::SelectNodeById(item.id.clone())),
            );
        }
    }
    details = details.push(impact_col);

    let file_findings: Vec<_> = app
        .snapshot
        .findings
        .iter()
        .filter(|f| !node.path.is_empty() && f.path == node.path)
        .collect();
    if !file_findings.is_empty() {
        let mut f_col = Column::new().spacing(5).push(
            text(format!("PITLORD ({})", file_findings.len()))
                .size(10)
                .color(ACCENT_LIGHT),
        );
        for f in file_findings.into_iter().take(12) {
            f_col = f_col.push(
                container(
                    column![
                        text(&f.rule_id).size(11).color(severity_color(&f.severity)),
                        text(&f.summary).size(11).color(TEXT_PRIMARY),
                    ]
                    .spacing(2),
                )
                .style(card_style)
                .padding(8)
                .width(Length::Fill),
            );
        }
        details = details.push(f_col);
    }

    details.into()
}

fn render_pitlord_view(app: &App) -> Element<'_, Message> {
    let filter = text_input(
        "Filter Pitlord findings by rule, path, or summary...",
        &app.search_query,
    )
    .on_input(Message::SearchChanged)
    .style(search_input_style)
    .padding(8)
    .size(13);

    let needle = app.search_query.to_ascii_lowercase();
    let mut list = Column::new().spacing(8);
    let mut shown = 0usize;
    for finding in &app.snapshot.findings {
        if !needle.is_empty()
            && !finding.rule_id.to_ascii_lowercase().contains(&needle)
            && !finding.path.to_ascii_lowercase().contains(&needle)
            && !finding.summary.to_ascii_lowercase().contains(&needle)
        {
            continue;
        }
        shown += 1;
        let loc = match finding.line {
            Some(line) => format!("{}:{line}", finding.path),
            None => finding.path.clone(),
        };
        let jump_path = finding.path.clone();
        let card = container(
            row![
                column![
                    row![
                        text(finding.severity.to_uppercase())
                            .size(10)
                            .color(severity_color(&finding.severity)),
                        Space::with_width(Length::Fixed(8.0)),
                        text(&finding.rule_id).size(12).color(ACCENT_LIGHT),
                    ],
                    text(&finding.summary).size(13).color(TEXT_PRIMARY),
                    text(loc).size(11).color(TEXT_MUTED),
                ]
                .spacing(3)
                .width(Length::Fill),
                button(text("View in Graph").size(11))
                    .style(subtle_button_style)
                    .padding([6, 10])
                    .on_press(Message::JumpToPath(jump_path)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .style(card_style)
        .padding(12)
        .width(Length::Fill);
        list = list.push(card);
        if shown >= 200 {
            break;
        }
    }
    if shown == 0 {
        list = list.push(
            text("No Pitlord findings match the current filter.")
                .size(13)
                .color(TEXT_MUTED),
        );
    }

    column![
        text("PITLORD FINDINGS").size(12).color(ACCENT_LIGHT),
        filter,
        scrollable(list).height(Length::Fill),
    ]
    .spacing(12)
    .padding(18)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn render_archivist_view(app: &App) -> Element<'_, Message> {
    let mut list = Column::new().spacing(8);
    if app.snapshot.docs.is_empty() {
        list = list.push(
            container(
                text("Archivist reported 0 documentation diagnostics.")
                    .size(13)
                    .color(STATUS_OK),
            )
            .style(card_style)
            .padding(14)
            .width(Length::Fill),
        );
    } else {
        for diag in app.snapshot.docs.iter().take(200) {
            let loc = match diag.line {
                Some(line) => format!("{}:{line}", diag.path),
                None => diag.path.clone(),
            };
            list = list.push(
                container(
                    column![
                        row![
                            text(diag.severity.to_uppercase())
                                .size(10)
                                .color(severity_color(&diag.severity)),
                            Space::with_width(Length::Fixed(8.0)),
                            text(&diag.code).size(12).color(ACCENT_LIGHT),
                        ],
                        text(&diag.message).size(13).color(TEXT_PRIMARY),
                        text(loc).size(11).color(TEXT_MUTED),
                    ]
                    .spacing(3),
                )
                .style(card_style)
                .padding(12)
                .width(Length::Fill),
            );
        }
    }

    column![
        text("ARCHIVIST DOCUMENTATION HEALTH")
            .size(12)
            .color(ACCENT_LIGHT),
        scrollable(list).height(Length::Fill),
    ]
    .spacing(12)
    .padding(18)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn render_status_view(app: &App) -> Element<'_, Message> {
    let mut lang_row = Row::new().spacing(10);
    for (lang, count) in &app.snapshot.graph.languages {
        lang_row = lang_row.push(
            container(
                column![
                    text(lang).size(12).color(language_color(lang)),
                    text(count.to_string()).size(16).color(TEXT_PRIMARY),
                ]
                .spacing(2),
            )
            .style(card_style)
            .padding([8, 12]),
        );
    }

    let mut bins = Column::new().spacing(6);
    for bin in &app.snapshot.binaries {
        let color = if bin.found && bin.matches_expected {
            STATUS_OK
        } else {
            SEVERITY_HIGH
        };
        let state = match (&bin.version, bin.found, bin.matches_expected) {
            (Some(v), true, true) => format!("ok ({v})"),
            (Some(v), true, false) => format!("version mismatch ({v})"),
            _ => "missing".to_owned(),
        };
        bins = bins.push(
            container(
                row![
                    text(&bin.name)
                        .size(13)
                        .color(TEXT_PRIMARY)
                        .width(Length::Fixed(140.0)),
                    text(state).size(12).color(color),
                ]
                .align_y(Alignment::Center),
            )
            .style(card_style)
            .padding([8, 12])
            .width(Length::Fill),
        );
    }

    let mut warnings = Column::new().spacing(4);
    for warning in &app.snapshot.warnings {
        warnings = warnings.push(text(warning).size(12).color(SEVERITY_HIGH));
    }

    let content = column![
        text("WORKSPACE STATUS & DOCTOR")
            .size(12)
            .color(ACCENT_LIGHT),
        container(
            column![
                text(format!("Repository: {}", app.config.repo.display()))
                    .size(13)
                    .color(TEXT_PRIMARY),
                text(format!(
                    "Snapshot: {}",
                    app.snapshot
                        .snapshot_id
                        .as_deref()
                        .unwrap_or("not synced yet")
                ))
                .size(12)
                .color(TEXT_MUTED),
            ]
            .spacing(4),
        )
        .style(card_style)
        .padding(12)
        .width(Length::Fill),
        text("LANGUAGES IN GRAPH").size(11).color(ACCENT_LIGHT),
        lang_row,
        text("TOOLCHAIN BINARIES").size(11).color(ACCENT_LIGHT),
        bins,
        warnings,
    ]
    .spacing(12);

    scrollable(container(content).padding(18).width(Length::Fill))
        .height(Length::Fill)
        .into()
}
