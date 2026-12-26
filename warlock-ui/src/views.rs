use iced::widget::{
    Canvas, Column, Row, Space, button, column, container, horizontal_rule, row, scrollable, text,
    text_input,
};
use iced::{Alignment, Element, Length};

use std::collections::BTreeMap;

use crate::App;
use crate::Message;
use crate::graph_canvas::GraphCanvas;
use crate::model::{DisplayToggle, GraphData, GraphNode, TerritoryCluster, ViewTab};
use crate::source_view;
use crate::theme::{
    ACCENT_LIGHT, SEVERITY_HIGH, SEVERITY_WARN, STATUS_OK, TEXT_MUTED, TEXT_PRIMARY, card_style,
    language_color, nav_button_style, primary_button_style, rail_style, search_input_style,
    selected_card_style, severity_color, subtle_button_style,
};

pub fn render_app(app: &App) -> Element<'_, Message> {
    let rail = render_rail(app);
    let body = match app.active_tab {
        ViewTab::Graph => render_graph_view(app),
        ViewTab::Territories => render_territories_view(app),
        ViewTab::Symbols => render_symbols_view(app),
        ViewTab::Source => source_view::render_source_view(app),
        ViewTab::Pitlord => render_pitlord_view(app),
        ViewTab::Archivist => render_archivist_view(app),
        ViewTab::Decisions => source_view::render_decisions_view(app),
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
            &format!("Arcana · 3D Graph ({})", app.snapshot.graph.nodes.len()),
            ViewTab::Graph,
            app.active_tab
        ),
        nav_item(
            &format!(
                "Territories · Clusters ({})",
                app.snapshot.graph.territories.len()
            ),
            ViewTab::Territories,
            app.active_tab
        ),
        nav_item(
            &format!("Lexicon · Symbols ({})", app.snapshot.graph.total_nodes),
            ViewTab::Symbols,
            app.active_tab
        ),
        nav_item("Explore · Source", ViewTab::Source, app.active_tab),
        nav_item(
            &format!("Pitlord · Hotspots ({})", app.snapshot.findings.len()),
            ViewTab::Pitlord,
            app.active_tab
        ),
        nav_item(
            &format!("Archivist · Codex ({})", app.snapshot.docs.len()),
            ViewTab::Archivist,
            app.active_tab
        ),
        nav_item(
            &format!("Decisions · ADRs ({})", app.adr_docs.len()),
            ViewTab::Decisions,
            app.active_tab
        ),
        nav_item("Sanctum · Status", ViewTab::Status, app.active_tab),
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

    let can_back = app.history_pos > 0;
    let can_fwd = app.history_pos + 1 < app.history.len();
    let toolbar = row![
        button(text("<").size(12))
            .style(subtle_button_style)
            .padding([8, 10])
            .on_press_maybe(can_back.then_some(Message::HistoryBack)),
        button(text(">").size(12))
            .style(subtle_button_style)
            .padding([8, 10])
            .on_press_maybe(can_fwd.then_some(Message::HistoryForward)),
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
        chip(
            "Isolate",
            app.display.isolate_neighborhood,
            Message::ToggleDisplay(DisplayToggle::Isolate)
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
        traced: &app.traced_path,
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

    details = details.push(
        row![
            button(text("Open Source").size(11))
                .style(primary_button_style)
                .padding([6, 10])
                .on_press(Message::OpenSource {
                    path: node.path.clone(),
                    line: node.line,
                    node: app.selected_node,
                }),
            button(text("Clear Focus").size(11))
                .style(subtle_button_style)
                .padding([6, 10])
                .on_press(Message::ClearFocus),
        ]
        .spacing(8),
    );

    let is_start = app.path_start == app.selected_node;
    let path_label = if is_start {
        "Pinned as Start"
    } else {
        "Set Path Start"
    };
    let mut path_row = Row::new().spacing(8);
    path_row = path_row.push(
        button(text(path_label).size(11))
            .style(nav_button_style(is_start))
            .padding([6, 10])
            .on_press_maybe((!is_start).then_some(Message::SetPathStart)),
    );
    if app.path_start.is_some() {
        path_row = path_row.push(
            button(text("Clear Path").size(11))
                .style(subtle_button_style)
                .padding([6, 10])
                .on_press(Message::ClearPath),
        );
    }
    details = details.push(path_row);
    if !app.traced_path.is_empty() {
        let chain = app
            .traced_path
            .iter()
            .map(|&i| app.snapshot.graph.nodes[i].name.clone())
            .collect::<Vec<_>>()
            .join(" -> ");
        details = details.push(
            container(
                column![
                    text(format!("TRACED PATH ({} hops)", app.traced_path.len() - 1))
                        .size(10)
                        .color(crate::theme::STATUS_OK),
                    text(chain).size(11).color(TEXT_PRIMARY),
                ]
                .spacing(4),
            )
            .style(card_style)
            .padding(10)
            .width(Length::Fill),
        );
    }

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
    details = details.push(render_neighbors(app));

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

fn severity_class(severity: &str) -> &'static str {
    match severity.to_ascii_lowercase().as_str() {
        "error" | "high" | "critical" => "high",
        "warning" | "warn" | "medium" => "warning",
        _ => "info",
    }
}

fn pitlord_summary_row(app: &App) -> Element<'_, Message> {
    let (mut high, mut warning, mut info) = (0usize, 0usize, 0usize);
    for finding in &app.snapshot.findings {
        match severity_class(&finding.severity) {
            "high" => high += 1,
            "warning" => warning += 1,
            _ => info += 1,
        }
    }
    container(
        row![
            text(format!("{high} high")).size(12).color(SEVERITY_HIGH),
            text("·").size(12).color(TEXT_MUTED),
            text(format!("{warning} warnings"))
                .size(12)
                .color(SEVERITY_WARN),
            text("·").size(12).color(TEXT_MUTED),
            text(format!("{info} info")).size(12).color(TEXT_MUTED),
        ]
        .spacing(8),
    )
    .style(card_style)
    .padding([8, 12])
    .width(Length::Fill)
    .into()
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

    let chips = row![
        chip(
            "All",
            app.pitlord_filter.is_none(),
            Message::SetPitlordFilter(None)
        ),
        chip(
            "High/Error",
            app.pitlord_filter.as_deref() == Some("high"),
            Message::SetPitlordFilter(Some("high".to_owned()))
        ),
        chip(
            "Warning",
            app.pitlord_filter.as_deref() == Some("warning"),
            Message::SetPitlordFilter(Some("warning".to_owned()))
        ),
        chip(
            "Info",
            app.pitlord_filter.as_deref() == Some("info"),
            Message::SetPitlordFilter(Some("info".to_owned()))
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let needle = app.search_query.to_ascii_lowercase();
    let mut list = Column::new().spacing(8);
    let mut shown = 0usize;
    for finding in &app.snapshot.findings {
        if let Some(want) = &app.pitlord_filter
            && severity_class(&finding.severity) != want.as_str()
        {
            continue;
        }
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
                column![
                    button(text("View in Graph").size(11))
                        .style(subtle_button_style)
                        .padding([6, 10])
                        .on_press(Message::JumpToPath(jump_path)),
                    button(text("Source").size(11))
                        .style(subtle_button_style)
                        .padding([6, 10])
                        .on_press(Message::OpenSource {
                            path: finding.path.clone(),
                            line: finding.line,
                            node: None,
                        }),
                ]
                .spacing(4),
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
        text("PITLORD HOTSPOTS").size(12).color(ACCENT_LIGHT),
        pitlord_summary_row(app),
        chips,
        filter,
        scrollable(list).height(Length::Fill),
    ]
    .spacing(12)
    .padding(18)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn archivist_health_card(app: &App) -> Element<'_, Message> {
    let docs = &app.snapshot.docs;
    let errors = docs
        .iter()
        .filter(|d| severity_class(&d.severity) == "high")
        .count();
    let warnings = docs
        .iter()
        .filter(|d| severity_class(&d.severity) == "warning")
        .count();
    let (label, color) = if docs.is_empty() {
        ("Healthy - 0 diagnostics".to_owned(), STATUS_OK)
    } else {
        (
            format!(
                "{} diagnostics ({} errors · {} warnings)",
                docs.len(),
                errors,
                warnings
            ),
            if errors > 0 {
                SEVERITY_HIGH
            } else {
                SEVERITY_WARN
            },
        )
    };
    container(text(label).size(13).color(color))
        .style(card_style)
        .padding(12)
        .width(Length::Fill)
        .into()
}

fn archivist_visible(diag: &crate::model::ArchivistDiagnostic, needle: &str) -> bool {
    needle.is_empty()
        || diag.code.to_ascii_lowercase().contains(needle)
        || diag.path.to_ascii_lowercase().contains(needle)
        || diag.message.to_ascii_lowercase().contains(needle)
}

fn render_archivist_view(app: &App) -> Element<'_, Message> {
    let needle = app.search_query.to_ascii_lowercase();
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
        for diag in app
            .snapshot
            .docs
            .iter()
            .filter(|d| archivist_visible(d, &needle))
            .take(200)
        {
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
        text("ARCHIVIST CODEX · DOCUMENTATION HEALTH")
            .size(12)
            .color(ACCENT_LIGHT),
        archivist_health_card(app),
        text_input(
            "Filter diagnostics by code, path, or message...",
            &app.search_query
        )
        .on_input(Message::SearchChanged)
        .style(search_input_style)
        .padding(8)
        .size(13),
        scrollable(list).height(Length::Fill),
    ]
    .spacing(12)
    .padding(18)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn render_status_view(app: &App) -> Element<'_, Message> {
    let max_count = app
        .snapshot
        .graph
        .languages
        .values()
        .copied()
        .max()
        .unwrap_or(1) as f32;
    let mut lang_col = Column::new().spacing(6);
    for (lang, count) in &app.snapshot.graph.languages {
        let width = 8.0 + 220.0 * (*count as f32) / max_count;
        lang_col = lang_col.push(
            row![
                text(lang)
                    .size(11)
                    .color(language_color(lang))
                    .width(Length::Fixed(80.0)),
                container(Space::new(Length::Fixed(width), Length::Fixed(8.0)))
                    .style(crate::theme::bar_style(language_color(lang))),
                text(count.to_string()).size(11).color(TEXT_MUTED),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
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
        lang_col,
        text("TELEMETRY").size(11).color(ACCENT_LIGHT),
        container(
            column![
                text(format!(
                    "{} nodes · {} edges · {} findings · {} docs",
                    app.snapshot.graph.total_nodes,
                    app.snapshot.graph.total_edges,
                    app.snapshot.findings.len(),
                    app.snapshot.docs.len()
                ))
                .size(12)
                .color(TEXT_PRIMARY),
                row![
                    text("Live auto-reload:").size(12).color(TEXT_MUTED),
                    button(text(if app.live_watch { "ON" } else { "OFF" }).size(11))
                        .style(if app.live_watch {
                            primary_button_style
                        } else {
                            subtle_button_style
                        })
                        .padding([4, 10])
                        .on_press(Message::ToggleLiveWatch),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(6),
        )
        .style(card_style)
        .padding(12)
        .width(Length::Fill),
        text("TOOLCHAIN BINARIES").size(11).color(ACCENT_LIGHT),
        bins,
        warnings,
    ]
    .spacing(12);

    scrollable(container(content).padding(18).width(Length::Fill))
        .height(Length::Fill)
        .into()
}

fn related_neighbor_indices(graph: &GraphData, index: usize) -> Vec<usize> {
    let mut neighbors: Vec<usize> = Vec::new();
    for edge in &graph.edges {
        let other = if edge.source == index {
            edge.target
        } else if edge.target == index {
            edge.source
        } else {
            continue;
        };
        if !neighbors.contains(&other) {
            neighbors.push(other);
        }
        if neighbors.len() >= 14 {
            break;
        }
    }
    neighbors
}

fn render_neighbors(app: &App) -> Element<'_, Message> {
    let mut col = Column::new().spacing(5);
    let Some(index) = app.selected_node else {
        return col.into();
    };
    if !app.impact.impacted_items.is_empty() {
        return col.into();
    }
    let neighbors = related_neighbor_indices(&app.snapshot.graph, index);
    col = col.push(
        text(format!("RELATED NEIGHBORS ({})", neighbors.len()))
            .size(10)
            .color(ACCENT_LIGHT),
    );
    for other in neighbors {
        let node = &app.snapshot.graph.nodes[other];
        col = col.push(
            button(
                column![
                    text(&node.name).size(12).color(TEXT_PRIMARY),
                    text(&node.path).size(10).color(TEXT_MUTED),
                ]
                .spacing(1),
            )
            .style(subtle_button_style)
            .padding([5, 8])
            .width(Length::Fill)
            .on_press(Message::FocusNodeIndex(other)),
        );
    }
    col.into()
}

fn territory_edge_counts(graph: &GraphData) -> BTreeMap<String, (usize, usize)> {
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for edge in &graph.edges {
        let (a, b) = (
            &graph.nodes[edge.source].cluster,
            &graph.nodes[edge.target].cluster,
        );
        if a == b {
            counts.entry(a.clone()).or_default().0 += 1;
        } else {
            counts.entry(a.clone()).or_default().1 += 1;
            counts.entry(b.clone()).or_default().1 += 1;
        }
    }
    counts
}

fn territory_finding_counts(app: &App) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for finding in &app.snapshot.findings {
        let cluster = crate::model::node_cluster(&finding.path);
        *counts.entry(cluster).or_default() += 1;
    }
    counts
}

fn territory_card<'a>(
    territory: &'a TerritoryCluster,
    internal: usize,
    cross: usize,
    findings: usize,
) -> Element<'a, Message> {
    let name = territory.name.clone();
    container(
        row![
            column![
                text(&territory.name).size(15).color(TEXT_PRIMARY),
                row![
                    text(&territory.dominant_language)
                        .size(11)
                        .color(language_color(&territory.dominant_language)),
                    Space::with_width(Length::Fixed(10.0)),
                    text(format!("{} nodes", territory.count))
                        .size(11)
                        .color(TEXT_MUTED),
                ],
                text(format!(
                    "internal edges {internal} - cross-territory {cross} - pitlord {findings}"
                ))
                .size(11)
                .color(TEXT_MUTED),
            ]
            .spacing(5)
            .width(Length::Fill),
            button(text("Fly to Territory").size(11))
                .style(subtle_button_style)
                .padding([7, 12])
                .on_press(Message::FocusTerritory(name)),
        ]
        .align_y(Alignment::Center),
    )
    .style(card_style)
    .padding(14)
    .width(Length::Fill)
    .into()
}

fn render_territories_view(app: &App) -> Element<'_, Message> {
    let edges = territory_edge_counts(&app.snapshot.graph);
    let findings = territory_finding_counts(app);
    let mut grid = Column::new().spacing(10);
    if app.snapshot.graph.territories.is_empty() {
        grid = grid.push(
            text("No territory clusters yet - sync a repository snapshot first.")
                .size(13)
                .color(TEXT_MUTED),
        );
    }
    for territory in &app.snapshot.graph.territories {
        let (internal, cross) = edges.get(&territory.name).copied().unwrap_or((0, 0));
        let count = findings.get(&territory.name).copied().unwrap_or(0);
        grid = grid.push(territory_card(territory, internal, cross, count));
    }
    column![
        text("TERRITORIES - TOP-LEVEL CLUSTERS")
            .size(12)
            .color(ACCENT_LIGHT),
        text("Each territory groups graph nodes by their top-level directory - a live map of the codebase's regions.")
            .size(11)
            .color(TEXT_MUTED),
        scrollable(grid).height(Length::Fill),
    ]
    .spacing(12)
    .padding(18)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn symbol_kind_filter(node: &GraphNode, kind: Option<&str>, needle: &str) -> bool {
    if let Some(kind) = kind
        && !node.kind.eq_ignore_ascii_case(kind)
    {
        return false;
    }
    needle.is_empty()
        || node.name.to_lowercase().contains(needle)
        || node.path.to_lowercase().contains(needle)
}

fn symbol_row<'a>(index: usize, node: &'a GraphNode) -> Element<'a, Message> {
    let degree = format!("{} links", node.degree);
    let src_btn = button(text("Src").size(10))
        .style(subtle_button_style)
        .padding([4, 8])
        .on_press(Message::OpenSource {
            path: node.path.clone(),
            line: node.line,
            node: Some(index),
        });
    row![
        button(
            row![
                text(&node.name)
                    .size(13)
                    .color(TEXT_PRIMARY)
                    .width(Length::FillPortion(3)),
                text(&node.kind)
                    .size(11)
                    .color(ACCENT_LIGHT)
                    .width(Length::Fixed(70.0)),
                text(&node.language)
                    .size(11)
                    .color(language_color(&node.language))
                    .width(Length::Fixed(70.0)),
                text(degree)
                    .size(11)
                    .color(TEXT_MUTED)
                    .width(Length::Fixed(60.0)),
                text(&node.path)
                    .size(11)
                    .color(TEXT_MUTED)
                    .width(Length::FillPortion(5)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .style(subtle_button_style)
        .padding([7, 10])
        .width(Length::Fill)
        .on_press(Message::FocusNodeIndex(index)),
        src_btn
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn render_symbols_view(app: &App) -> Element<'_, Message> {
    let mut kinds: Vec<String> = app
        .snapshot
        .graph
        .nodes
        .iter()
        .map(|n| n.kind.clone())
        .collect();
    kinds.sort();
    kinds.dedup();

    let mut chips = row![chip(
        "All",
        app.symbol_filter.is_none(),
        Message::SetSymbolFilter(None)
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    for kind in kinds.iter().take(8) {
        let active = app.symbol_filter.as_deref() == Some(kind.as_str());
        chips = chips.push(chip(
            kind,
            active,
            Message::SetSymbolFilter(Some(kind.clone())),
        ));
    }

    let needle = app.search_query.to_lowercase();
    let mut list = Column::new().spacing(4);
    let mut shown = 0usize;
    for (index, node) in app.snapshot.graph.nodes.iter().enumerate() {
        if !symbol_kind_filter(node, app.symbol_filter.as_deref(), &needle) {
            continue;
        }
        list = list.push(symbol_row(index, node));
        shown += 1;
        if shown >= 250 {
            break;
        }
    }
    if shown == 0 {
        list = list.push(
            text("No symbols match the current filters.")
                .size(13)
                .color(TEXT_MUTED),
        );
    }

    column![
        text("LEXICON - SYMBOL INDEX").size(12).color(ACCENT_LIGHT),
        text_input("Search symbols by name or path...", &app.search_query)
            .on_input(Message::SearchChanged)
            .style(search_input_style)
            .padding(8)
            .size(13),
        chips,
        scrollable(list).height(Length::Fill),
    ]
    .spacing(10)
    .padding(18)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
