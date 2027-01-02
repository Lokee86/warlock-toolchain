use iced::widget::{
    Column, Row, Space, button, column, container, row, scrollable, text, text_input,
};
use iced::{Alignment, Element, Length};

use std::collections::BTreeMap;

use crate::App;
use crate::Message;
use crate::labels::{hint, number, quantity};

use crate::model::{GraphData, GraphNode, TerritoryCluster, ViewTab};
use crate::source_view;
use crate::theme::{
    self, card_style, language_color, nav_button_style, primary_button_style, search_input_style,
    selected_card_style, severity_color, subtle_button_style,
};
pub fn render_app(app: &App) -> Element<'_, Message> {
    if app.active_tab == ViewTab::Graph
        && app.explorer.expanded
        && !app.snapshot.graph.nodes.is_empty()
    {
        return crate::explorer::view(app);
    }
    let rail = crate::shell::rail(app);
    let body = match app.active_tab {
        ViewTab::Graph => crate::explorer::view(app),
        ViewTab::Territories => render_territories_view(app),
        ViewTab::Symbols => render_symbols_view(app),
        ViewTab::Source => source_view::render_source_view(app),
        ViewTab::Pitlord => render_pitlord_view(app),
        ViewTab::Archivist => render_archivist_view(app),
        ViewTab::Decisions => source_view::render_decisions_view(app),
        ViewTab::Status => render_status_view(app),
    };
    row![
        rail,
        column![crate::shell::heading(app), body].width(Length::Fill)
    ]
    .height(Length::Fill)
    .width(Length::Fill)
    .into()
}

fn chip<'a>(label: &str, active: bool, message: Message) -> Element<'a, Message> {
    button(text(label.to_owned()).size(12))
        .style(nav_button_style(active))
        .padding([5, 9])
        .on_press(message)
        .into()
}

pub fn render_node_details<'a>(app: &'a App, node: &'a GraphNode) -> Element<'a, Message> {
    let mut details = Column::new().spacing(12).push(
        text("Inspector")
            .font(theme::DISPLAY)
            .size(19)
            .style(theme::gold),
    );
    details = details.push(
        container(
            column![
                text(node.kind.to_uppercase()).size(11).style(theme::accent),
                text(&node.name).size(16),
                text(&node.path).size(12).style(theme::muted),
                row![
                    text(node.language_label()).size(12).style(|t| text::Style {
                        color: Some(theme::language_ink(&node.language, t))
                    }),
                    Space::new().width(Length::Fixed(10.0)),
                    text(
                        node.line
                            .map(|l| format!("line {l}"))
                            .unwrap_or_else(|| "file".to_owned())
                    )
                    .size(12)
                    .style(theme::muted),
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
            button(text("Source").size(12))
                .style(primary_button_style)
                .padding([6, 10])
                .on_press(Message::OpenSource {
                    path: node.path.clone(),
                    line: node.line,
                    node: app.selected_node,
                }),
            button(text("Back").size(12))
                .style(subtle_button_style)
                .padding([6, 10])
                .on_press(Message::ClearFocus),
        ]
        .spacing(8),
    );

    if let Some(&i) = app.snapshot.graph.catalog.ids.get(&node.id) {
        details = details.push(
            button(text("What if?").size(13))
                .style(primary_button_style)
                .padding([7, 10])
                .on_press(Message::Explore(crate::explorer::Action::Choose(i))),
        );
    }

    let is_start = app.path_start == app.selected_node;
    let path_label = if is_start {
        "Pinned as Start"
    } else {
        "Set Path Start"
    };
    let mut path_row = Row::new().spacing(8);
    path_row = path_row.push(
        hint(button(text(path_label).size(12))
            .style(nav_button_style(is_start))
            .padding([6, 10])
            .on_press_maybe((!is_start).then_some(Message::SetPathStart)),
         "Select a second symbol to trace the shortest directed call path from this one. Each call edge is one hop."),
    );
    if app.path_start.is_some() {
        path_row = path_row.push(
            button(text("Clear Path").size(12))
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
                    text(format!(
                        "CALL PATH · {}",
                        quantity(app.traced_path.len() - 1, "hop")
                    ))
                    .size(11)
                    .color(app.skin.colors().ok),
                    text(chain).size(12),
                ]
                .spacing(4),
            )
            .style(card_style)
            .padding(10)
            .width(Length::Fill),
        );
    } else if app.path_start.is_some() && !is_start {
        details = details.push(
            text("No directed call path found on this map.")
                .size(12)
                .style(theme::muted),
        );
    }

    details
        .push(impact_preview(app))
        .push(render_neighbors(app))
        .extend(file_findings_preview(app, node).map(Element::from))
        .into()
}

fn impact_preview(app: &App) -> Column<'_, Message> {
    let impact_header = if app.impact_pending || app.impact_error.is_some() {
        "ARCANA IMPACT".into()
    } else {
        format!(
            "ARCANA IMPACT · {}",
            quantity(app.impact.total, "dependent")
        )
    };
    let mut impact_col = Column::new()
        .spacing(5)
        .push(hint(text(impact_header).size(11).style(theme::accent),
            "Arcana follows dependencies up to four hops from this symbol, independent of map filters and What if? options."));
    if app.impact_pending {
        impact_col = impact_col.push(
            text(format!("{} Querying Arcana…", app.spinner_glyph()))
                .size(13)
                .style(theme::muted),
        );
    } else if let Some(error) = &app.impact_error {
        impact_col = impact_col.push(text(error).size(13).color(app.skin.colors().error));
    } else if app.impact.impacted_items.is_empty() {
        impact_col = impact_col.push(
            text("No downstream dependents reported.")
                .size(12)
                .style(theme::muted),
        );
    } else {
        if app.impact.total > 24 {
            impact_col = impact_col.push(
                text("First 24 dependents · up to 4 hops")
                    .size(13)
                    .style(theme::muted),
            );
        }
        for item in app.impact.impacted_items.iter().take(24) {
            let on_map = app.snapshot.graph.ids.contains_key(&item.id);
            let label = format!("{} · {}", quantity(item.depth as usize, "hop"), item.name);
            impact_col = impact_col.push(
                button(
                    column![
                        text(label).size(13),
                        text(&item.path).size(12).style(theme::muted),
                        text(if on_map {
                            "View on map"
                        } else {
                            "Outside map · open source"
                        })
                        .style(theme::accent)
                        .size(12),
                    ]
                    .spacing(1),
                )
                .style(subtle_button_style)
                .padding([5, 8])
                .width(Length::Fill)
                .on_press(if on_map {
                    Message::SelectNodeById(item.id.clone())
                } else {
                    Message::OpenSource {
                        path: item.path.clone(),
                        line: item.line,
                        node: None,
                    }
                }),
            );
        }
    }
    impact_col
}

fn file_findings_preview<'a>(app: &'a App, node: &GraphNode) -> Option<Column<'a, Message>> {
    if app.snapshot.findings_error.is_some() {
        return Some(column![
            text("Pitlord unavailable").size(12).style(theme::muted)
        ]);
    }
    let file_findings: Vec<_> = app
        .snapshot
        .findings
        .iter()
        .filter(|f| !node.path.is_empty() && f.path == node.path)
        .collect();
    if file_findings.is_empty() {
        return None;
    }
    let mut f_col = Column::new().spacing(5).push(
        text(if file_findings.len() > 12 {
            format!(
                "PITLORD · First 12 of {} findings in file",
                number(file_findings.len())
            )
        } else {
            format!(
                "PITLORD · {} in file",
                quantity(file_findings.len(), "finding")
            )
        })
        .size(11)
        .style(theme::accent),
    );
    for f in file_findings.into_iter().take(12) {
        f_col = f_col.push(
            container(
                column![
                    text(&f.rule_id)
                        .size(12)
                        .color(severity_color(&f.severity, app.skin.colors())),
                    crate::labels::finding_summary(f, 12.0),
                ]
                .spacing(2),
            )
            .style(card_style)
            .padding(8)
            .width(Length::Fill),
        );
    }
    Some(f_col)
}

pub fn severity_class(severity: &str) -> &'static str {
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
            hint(text("Full scan").size(13).style(theme::accent),
                 "Totals before any map selection, severity filter or search. High includes errors and critical findings."),
            text(format!("{} high", number(high)))
                .size(13)
                .color(app.skin.colors().error),
            text("·").size(13).style(theme::muted),
            text(quantity(warning, "warning"))
                .size(13)
                .color(app.skin.colors().warn),
            text("·").size(13).style(theme::muted),
            text(format!("{} info", number(info)))
                .size(13)
                .style(theme::muted),
        ]
        .spacing(8),
    )
    .style(card_style)
    .padding([8, 12])
    .width(Length::Fill)
    .into()
}

fn pitlord_result_label(shown: usize, scope: Option<&crate::FindingScope>, total: usize) -> String {
    match scope {
        Some(scope) => format!(
            "Showing {} of {} in map selection · {}",
            number(shown),
            quantity(scope.indices.len(), "finding"),
            scope.name
        ),
        None => format!(
            "Showing {} of {} in full scan",
            number(shown),
            quantity(total, "finding")
        ),
    }
}

fn render_pitlord_view(app: &App) -> Element<'_, Message> {
    if app.busy {
        return container(text(format!(
            "{} Scanning for findings…{}",
            app.spinner_glyph(),
            app.busy_elapsed_suffix()
        )))
        .padding(22)
        .into();
    }
    if let Some(error) = &app.snapshot.findings_error {
        return unavailable(error);
    }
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
    for (i, finding) in app.snapshot.findings.iter().enumerate() {
        if app
            .finding_scope
            .as_ref()
            .is_some_and(|scope| !scope.indices.contains(&i))
        {
            continue;
        }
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
        let on_map = app.snapshot.graph.paths.contains_key(&finding.path);
        let card = container(
            row![
                column![
                    row![
                        text(finding.severity.to_uppercase())
                            .size(11)
                            .color(severity_color(&finding.severity, app.skin.colors())),
                        Space::new().width(Length::Fixed(8.0)),
                        text(&finding.rule_id).size(13).style(theme::accent),
                    ],
                    crate::labels::finding_summary(finding, 13.0),
                    text(loc).size(12).style(theme::muted),
                ]
                .spacing(3)
                .width(Length::Fill),
                column![
                    button(text(if on_map { "View on map" } else { "Outside map" }).size(12))
                        .style(subtle_button_style)
                        .padding([6, 10])
                        .on_press_maybe(on_map.then(|| Message::JumpToPath(finding.path.clone()))),
                    button(text("Source").size(12))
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
    }
    if shown == 0 {
        list = list.push(
            text("No Pitlord findings match the current filter.")
                .size(13)
                .style(theme::muted),
        );
    }

    let mut results = row![
        text(pitlord_result_label(
            shown,
            app.finding_scope.as_ref(),
            app.snapshot.findings.len()
        ))
        .size(13)
        .style(theme::gold)
        .width(Length::Fill)
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if app.finding_scope.is_some() {
        results = results.push(hint(
            button(text("Clear selection").size(12))
                .padding([5, 9])
                .style(subtle_button_style)
                .on_press(Message::ClearFindingScope),
            "Search the full scan. Keep the current severity and search text.",
        ));
    }
    column![
        pitlord_summary_row(app),
        chips,
        filter,
        results,
        scrollable(list.padding(iced::Padding::default().right(14))).height(Length::Fill),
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
        ("Healthy - 0 diagnostics".to_owned(), app.skin.colors().ok)
    } else {
        (
            format!(
                "Full check · {} ({} · {})",
                quantity(docs.len(), "diagnostic"),
                quantity(errors, "error"),
                quantity(warnings, "warning")
            ),
            if errors > 0 {
                app.skin.colors().error
            } else {
                app.skin.colors().warn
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

fn unavailable(error: &str) -> Element<'_, Message> {
    container(
        column![
            text("Results unavailable")
                .font(theme::DISPLAY)
                .size(20)
                .style(theme::gold),
            text(error).size(14).style(theme::muted),
            button("Workspace status")
                .on_press(Message::SelectTab(ViewTab::Status))
                .style(subtle_button_style),
        ]
        .spacing(14),
    )
    .padding(24)
    .into()
}

fn list_summary(matches: usize, limit: usize, unit: &str) -> String {
    if matches > limit {
        format!(
            "Showing {} of {} matching {unit}s",
            number(limit),
            number(matches)
        )
    } else {
        format!(
            "{} matching {unit}{}",
            number(matches),
            if matches == 1 { "" } else { "s" }
        )
    }
}

fn render_archivist_view(app: &App) -> Element<'_, Message> {
    if let Some(error) = &app.snapshot.docs_error {
        return unavailable(error);
    }
    if app.busy {
        return container(text(format!(
            "{} Checking documentation…{}",
            app.spinner_glyph(),
            app.busy_elapsed_suffix()
        )))
        .padding(22)
        .into();
    }
    let needle = app.search_query.to_ascii_lowercase();
    let mut list = Column::new().spacing(8);
    let mut matches = 0;
    for diag in app
        .snapshot
        .docs
        .iter()
        .filter(|d| archivist_visible(d, &needle))
    {
        matches += 1;
        if matches > 200 {
            continue;
        }
        let loc = match diag.line {
            Some(line) => format!("{}:{line}", diag.path),
            None => diag.path.clone(),
        };
        list = list.push(
            container(
                column![
                    row![
                        text(diag.severity.to_uppercase())
                            .size(11)
                            .color(severity_color(&diag.severity, app.skin.colors())),
                        Space::new().width(Length::Fixed(8.0)),
                        text(&diag.code).size(13).style(theme::accent),
                    ],
                    text(&diag.message).size(13),
                    text(loc).size(12).style(theme::muted),
                ]
                .spacing(3),
            )
            .style(card_style)
            .padding(12)
            .width(Length::Fill),
        );
    }

    column![
        archivist_health_card(app),
        text_input(
            "Filter diagnostics by code, path, or message...",
            &app.search_query
        )
        .on_input(Message::SearchChanged)
        .style(search_input_style)
        .padding(8)
        .size(13),
    ]
    .extend(
        (!needle.is_empty() || matches > 200)
            .then(|| {
                text(list_summary(matches, 200, "diagnostic"))
                    .size(13)
                    .style(theme::gold)
            })
            .map(Element::from),
    )
    .push(scrollable(list.padding(iced::Padding::default().right(14))).height(Length::Fill))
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
                    .size(12)
                    .style(|t| text::Style {
                        color: Some(theme::language_ink(lang, t))
                    })
                    .width(Length::Fixed(80.0)),
                container(
                    Space::new()
                        .width(Length::Fixed(width))
                        .height(Length::Fixed(8.0))
                )
                .style(crate::theme::bar_style(language_color(lang))),
                text(number(*count)).size(12).style(theme::muted),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }

    let mut bins = Column::new().spacing(6);
    for bin in &app.snapshot.binaries {
        let color = if bin.found && bin.matches_expected {
            app.skin.colors().ok
        } else {
            app.skin.colors().error
        };
        let state = match (&bin.version, bin.found, bin.matches_expected) {
            (Some(v), true, true) => format!("ok ({v})"),
            (Some(v), true, false) => format!("version mismatch ({v})"),
            _ => "missing".to_owned(),
        };
        bins = bins.push(
            container(
                row![
                    text(&bin.name).size(13).width(Length::Fixed(140.0)),
                    text(state).size(13).color(color),
                ]
                .align_y(Alignment::Center),
            )
            .style(card_style)
            .padding([8, 12])
            .width(Length::Fill),
        );
    }

    let count = |n: usize, failed: bool| {
        if app.busy {
            format!("{} Checking", app.spinner_glyph())
        } else if failed {
            "Unavailable".to_owned()
        } else {
            number(n)
        }
    };
    let mut warnings = Column::new().spacing(4);
    for warning in &app.snapshot.warnings {
        warnings = warnings.push(text(warning).size(13).color(app.skin.colors().error));
    }

    let content = column![
        container(
            column![
                text(format!("Repository: {}", app.config.repo.display())).size(13),
                text(format!(
                    "Semantic snapshot: {}",
                    app.snapshot.publication.as_ref().map_or("not available",|p| p.snapshot_id.as_str())
                ))
                .size(13)
                .style(theme::muted),
                text(format!(
                    "Generation: {}",
                    app.snapshot.publication.as_ref().map_or("not available",|p| p.generation.as_str())
                ))
                .size(13)
                .style(theme::muted),
            ]
            .spacing(4),
        )
        .style(card_style)
        .padding(12)
        .width(Length::Fill),
        hint(text("GRAPH NODES BY LANGUAGE").size(12).style(theme::accent),
            "Counts every loaded node, including files, methods and parameters. The longest bar is the most common language."),
        lang_col,
        text("LOADED GRAPH AND CHECKS").size(12).style(theme::accent),
        container(
            column![
                text(format!(
                    "{} · {} · Pitlord findings {} · Archivist diagnostics {}",
                    quantity(app.snapshot.graph.nodes.len(), "node"),
                    quantity(app.snapshot.graph.edges.len(), "edge"),
                    count(
                        app.snapshot.findings.len(),
                        app.snapshot.findings_error.is_some()
                    ),
                    count(app.snapshot.docs.len(), app.snapshot.docs_error.is_some())
                ))
                .size(13),
                row![
                    text("Live auto-reload:").size(13).style(theme::muted),
                    hint(button(text(if app.live_watch { "ON" } else { "OFF" }).size(12))
                        .style(if app.live_watch {
                            primary_button_style
                        } else {
                            subtle_button_style
                        })
                        .padding([4, 10])
                        .on_press(Message::ToggleLiveWatch),
                            "Check for a newly published snapshot every two seconds. Reloading clears map selections and filters. Scan to index source edits."),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(6),
        )
        .style(card_style)
        .padding(12)
        .width(Length::Fill),
        text("TOOLCHAIN VERSIONS").size(12).style(theme::accent),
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
    for &id in graph.outgoing[index].iter().chain(&graph.incoming[index]) {
        let edge = &graph.edges[id];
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
        if neighbors.len() > 14 {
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
        text(if neighbors.len() > 14 {
            "NEIGHBORS · First 14".into()
        } else {
            format!("NEIGHBORS · {}", number(neighbors.len()))
        })
        .size(11)
        .style(theme::accent),
    );
    for other in neighbors.into_iter().take(14) {
        let node = &app.snapshot.graph.nodes[other];
        col = col.push(
            button(
                column![
                    text(&node.name).size(13),
                    text(&node.path).size(11).style(theme::muted),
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

fn territory_finding_counts(
    snapshot: &crate::model::WorkspaceSnapshot,
) -> Option<BTreeMap<String, usize>> {
    if snapshot.findings_error.is_some() {
        return None;
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for finding in &snapshot.findings {
        let cluster = crate::network::region_name(&finding.path, snapshot.graph.catalog.nested);
        *counts.entry(cluster).or_default() += 1;
    }
    Some(counts)
}

fn territory_result(counts: Option<&BTreeMap<String, usize>>, name: &str) -> String {
    match counts {
        Some(counts) => quantity(counts.get(name).copied().unwrap_or(0), "Pitlord finding"),
        None => "Pitlord unavailable".to_owned(),
    }
}

fn territory_card<'a>(
    territory: &'a TerritoryCluster,
    internal: usize,
    cross: usize,
    findings: String,
) -> Element<'a, Message> {
    let name = territory.name.clone();
    container(
        row![
            column![
                text(&territory.name).size(15),
                row![
                    text(&territory.dominant_language)
                        .size(12)
                        .style(|t| text::Style {
                            color: Some(theme::language_ink(&territory.dominant_language, t))
                        }),
                    Space::new().width(Length::Fixed(10.0)),
                    text(quantity(territory.count, "node"))
                        .size(12)
                        .style(theme::muted),
                ],
                hint(
                    text(format!("{}  ·  {}  ·  {findings}", quantity(internal, "internal edge"), quantity(cross, "cross-territory edge")))
                        .size(12).style(theme::muted),
                    "Internal edges stay inside this territory. A crossing counts at both ends. These totals include all edge types, regardless of map filters.",
                ),
            ]
            .spacing(5)
            .width(Length::Fill),
            button(text("Focus on map").size(12))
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
    if app.busy {
        return container(text("Checking territories…")).padding(18).into();
    }
    let edges = territory_edge_counts(&app.snapshot.graph);
    let findings = territory_finding_counts(&app.snapshot);
    let mut grid = Column::new().spacing(10);
    if app.snapshot.graph.territories.is_empty() {
        grid = grid.push(
            text("No territory clusters yet - scan the repository first.")
                .size(13)
                .style(theme::muted),
        );
    }
    for territory in &app.snapshot.graph.territories {
        let (internal, cross) = edges.get(&territory.name).copied().unwrap_or((0, 0));
        let count = territory_result(findings.as_ref(), &territory.name);
        grid = grid.push(territory_card(territory, internal, cross, count));
    }
    let header: Element<'_, Message> = if findings.is_some() {
        text("All loaded territories · Node and edge counts ignore map filters.")
            .size(13)
            .style(theme::muted)
            .into()
    } else {
        row![
            text("Pitlord findings unavailable")
                .size(13)
                .color(app.skin.colors().warn),
            button(text("Check Status").size(13))
                .on_press(Message::SelectTab(ViewTab::Status))
                .style(subtle_button_style),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
    };
    column![
        header,
        scrollable(grid.padding(iced::Padding::default().right(14))).height(Length::Fill),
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

fn symbol_row<'a>(index: usize, graph: &'a GraphData) -> Element<'a, Message> {
    let node = &graph.nodes[index];
    let degree = quantity(node.degree, "edge");
    let src_btn = button(text("Source").size(12))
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
                text(&node.name).size(13).width(Length::FillPortion(3)),
                text(&node.kind)
                    .size(12)
                    .style(theme::accent)
                    .width(Length::Fixed(70.0)),
                text(node.language_label())
                    .size(12)
                    .style(|t| text::Style {
                        color: Some(theme::language_ink(&node.language, t))
                    })
                    .width(Length::Fixed(70.0)),
                hint(text(degree).size(12).style(theme::muted).width(Length::Fixed(87.0)),
                    format!("{} incoming · {} outgoing. Includes every relationship type. A neighbor can have several edges.",
                        number(graph.incoming[index].len()), number(graph.outgoing[index].len()))),
                text(&node.path)
                    .size(12)
                    .style(theme::muted)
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
    let mut kinds: Vec<_> = app.snapshot.graph.kinds.iter().cloned().collect();
    kinds.insert(0, "All kinds".into());
    let chips = iced::widget::pick_list(
        kinds,
        Some(
            app.symbol_filter
                .clone()
                .unwrap_or_else(|| "All kinds".into()),
        ),
        |v| Message::SetSymbolFilter((v != "All kinds").then_some(v)),
    )
    .text_size(13)
    .padding(7)
    .style(theme::dropdown)
    .menu_style(theme::menu);
    let needle = app.search_query.to_lowercase();
    let mut list = Column::new().spacing(4);
    let graph = &app.snapshot.graph;
    let mut hits = graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| symbol_kind_filter(node, app.symbol_filter.as_deref(), &needle));
    let mut shown = 0usize;
    for (index, _) in hits.by_ref().take(app.symbol_limit) {
        list = list.push(symbol_row(index, graph));
        shown += 1;
    }
    let matches = if needle.is_empty() && app.symbol_filter.is_none() {
        graph.nodes.len()
    } else {
        shown + hits.count()
    };
    if matches > shown {
        list = list.push(
            button(text("Show more symbols").size(13))
                .style(subtle_button_style)
                .padding(8)
                .on_press(Message::MoreSymbols),
        );
    }
    if shown == 0 {
        list = list.push(
            text("No symbols match the current filters.")
                .size(13)
                .style(theme::muted),
        );
    }

    column![
        row![
            text_input("Search symbols by name or path...", &app.search_query)
                .on_input(Message::SearchChanged)
                .style(search_input_style)
                .padding(8)
                .size(13),
            chips
        ]
        .spacing(10),
        text(list_summary(matches, app.symbol_limit, "node"))
            .size(13)
            .style(theme::gold),
        scrollable(list.padding(iced::Padding::default().right(14))).height(Length::Fill),
    ]
    .spacing(10)
    .padding(18)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{WorkspaceSnapshot, parse_pitlord_findings};
    use serde_json::json;

    #[test]
    fn failed_scan_never_looks_like_a_clean_territory() {
        let mut snapshot = WorkspaceSnapshot::default();
        let name = "crates/writer";
        let label =
            |s: &WorkspaceSnapshot| territory_result(territory_finding_counts(s).as_ref(), name);
        assert_eq!(label(&snapshot), "0 Pitlord findings");
        snapshot.findings = parse_pitlord_findings(&json!({"findings":[
            {"path":"crates/writer/lib.rs"}, {"path":"crates/other/main.rs"}
        ]}));
        assert_eq!(label(&snapshot), "1 Pitlord finding");
        snapshot.findings_error = Some("stale snapshot".into());
        assert_eq!(label(&snapshot), "Pitlord unavailable");
        snapshot.findings.clear();
        assert_eq!(label(&snapshot), "Pitlord unavailable");
        snapshot.findings_error = None;
        assert_eq!(label(&snapshot), "0 Pitlord findings");
    }

    #[test]
    fn list_and_scan_counts_label_their_scope() {
        let scope = crate::FindingScope {
            name: "writer".into(),
            indices: (0..152).collect(),
        };
        assert_eq!(
            pitlord_result_label(3, Some(&scope), 554),
            "Showing 3 of 152 findings in map selection · writer"
        );
        assert_eq!(
            pitlord_result_label(3, None, 554),
            "Showing 3 of 554 findings in full scan"
        );
        assert_eq!(list_summary(1, 200, "node"), "1 matching node");
        assert_eq!(
            list_summary(1_001, 200, "node"),
            "Showing 200 of 1,001 matching nodes"
        );
    }
}
