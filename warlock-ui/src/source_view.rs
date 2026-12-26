use iced::widget::{
    Column, Space, button, column, container, horizontal_rule, row, scrollable, text,
};
use iced::{Alignment, Element, Font, Length};

use crate::App;
use crate::Message;
use crate::model::SourceFile;
use crate::theme::{
    ACCENT_LIGHT, BG_SELECTED, STATUS_OK, TEXT_MUTED, TEXT_PRIMARY, card_style,
    primary_button_style, rail_style, severity_color, subtle_button_style,
};

fn code_line<'a>(line_no: u64, content: &'a str, focused: bool) -> Element<'a, Message> {
    let gutter = text(format!("{line_no:>4}"))
        .size(11.5)
        .font(Font::MONOSPACE)
        .color(if focused { ACCENT_LIGHT } else { TEXT_MUTED })
        .width(Length::Fixed(46.0));
    let body = text(content)
        .size(11.5)
        .font(Font::MONOSPACE)
        .color(if focused { TEXT_PRIMARY } else { TEXT_MUTED });
    let line_row = row![gutter, body].spacing(8);
    if focused {
        container(line_row)
            .style(|_| iced::widget::container::Style {
                background: Some(iced::Background::Color(BG_SELECTED)),
                ..Default::default()
            })
            .width(Length::Fill)
            .into()
    } else {
        line_row.into()
    }
}

fn source_code_pane<'a>(source: &'a SourceFile) -> Element<'a, Message> {
    let mut lines = Column::new().spacing(1);
    for (offset, content) in source.lines.iter().enumerate() {
        let line_no = source.start_line + offset as u64;
        lines = lines.push(code_line(
            line_no,
            content,
            source.focus_line == Some(line_no),
        ));
    }
    scrollable(lines)
        .height(Length::Fill)
        .width(Length::Fill)
        .into()
}

fn source_symbol_list<'a>(app: &'a App, path: &str) -> Element<'a, Message> {
    let mut col = Column::new().spacing(3);
    let mut count = 0usize;
    for (index, node) in app.snapshot.graph.nodes.iter().enumerate() {
        if node.path != path {
            continue;
        }
        count += 1;
        let line_label = node.line.map(|l| format!("line {l}")).unwrap_or_default();
        col = col.push(
            button(
                row![
                    text(&node.name)
                        .size(11)
                        .color(TEXT_PRIMARY)
                        .width(Length::Fill),
                    text(format!("{} {line_label}", node.kind))
                        .size(10)
                        .color(TEXT_MUTED),
                ]
                .align_y(Alignment::Center),
            )
            .style(subtle_button_style)
            .padding([4, 8])
            .width(Length::Fill)
            .on_press(Message::OpenSourceLine {
                path: path.to_owned(),
                line: node.line,
                node: Some(index),
            }),
        );
        if count >= 60 {
            break;
        }
    }
    if count == 0 {
        col = col.push(
            text("No symbols indexed in this file.")
                .size(11)
                .color(TEXT_MUTED),
        );
    }
    col.into()
}

fn file_node_indices(app: &App, path: &str) -> Vec<usize> {
    app.snapshot
        .graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.path == path)
        .map(|(i, _)| i)
        .collect()
}

fn source_call_list<'a>(app: &'a App, path: &str, incoming: bool) -> Element<'a, Message> {
    let file_nodes = file_node_indices(app, path);
    let mut rows = Column::new().spacing(3);
    let mut count = 0usize;
    for edge in &app.snapshot.graph.edges {
        let (inside, outside) = if incoming {
            (edge.target, edge.source)
        } else {
            (edge.source, edge.target)
        };
        if !file_nodes.contains(&inside) || file_nodes.contains(&outside) {
            continue;
        }
        let other = &app.snapshot.graph.nodes[outside];
        rows = rows.push(
            button(
                column![
                    text(&other.name).size(11).color(TEXT_PRIMARY),
                    text(&other.path).size(9).color(TEXT_MUTED),
                ]
                .spacing(1),
            )
            .style(subtle_button_style)
            .padding([4, 8])
            .width(Length::Fill)
            .on_press(Message::FocusNodeIndex(outside)),
        );
        count += 1;
        if count >= 25 {
            break;
        }
    }
    if count == 0 {
        rows = rows.push(text("None reported.").size(11).color(TEXT_MUTED));
    }
    rows.into()
}

fn source_finding_list<'a>(app: &'a App, path: &str) -> Element<'a, Message> {
    let mut col = Column::new().spacing(4);
    let mut count = 0usize;
    for finding in &app.snapshot.findings {
        if finding.path != path {
            continue;
        }
        col = col.push(
            container(
                column![
                    text(&finding.rule_id)
                        .size(10)
                        .color(severity_color(&finding.severity)),
                    text(&finding.summary).size(11).color(TEXT_PRIMARY),
                ]
                .spacing(2),
            )
            .style(card_style)
            .padding(7)
            .width(Length::Fill),
        );
        count += 1;
        if count >= 20 {
            break;
        }
    }
    if count == 0 {
        col = col.push(
            text("Clean — no findings on this file.")
                .size(11)
                .color(STATUS_OK),
        );
    }
    col.into()
}

fn source_side_pane<'a>(app: &'a App, path: &str) -> Element<'a, Message> {
    let content = column![
        text("SYMBOLS IN THIS FILE").size(10).color(ACCENT_LIGHT),
        source_symbol_list(app, path),
        horizontal_rule(1),
        text("INCOMING CALLERS").size(10).color(ACCENT_LIGHT),
        source_call_list(app, path, true),
        horizontal_rule(1),
        text("OUTGOING CALLS").size(10).color(ACCENT_LIGHT),
        source_call_list(app, path, false),
        horizontal_rule(1),
        text("PITLORD").size(10).color(ACCENT_LIGHT),
        source_finding_list(app, path),
    ]
    .spacing(8);
    container(scrollable(content).height(Length::Fill))
        .style(rail_style)
        .padding(12)
        .width(Length::Fixed(300.0))
        .height(Length::Fill)
        .into()
}

pub fn render_source_view(app: &App) -> Element<'_, Message> {
    let Some(source) = &app.source else {
        let hint = match &app.source_error {
            Some(err) => format!("Source reader: {err}"),
            None => "Open a file from the Graph, Symbols, or Pitlord views.".to_owned(),
        };
        return container(text(hint).size(13).color(TEXT_MUTED))
            .padding(24)
            .width(Length::Fill)
            .into();
    };
    let breadcrumb = match source.focus_line {
        Some(line) => format!("{}:{line}", source.path),
        None => source.path.clone(),
    };
    let focus_btn = match app.source_node {
        Some(index) => button(text("Focus in 3D Graph").size(11))
            .style(primary_button_style)
            .padding([6, 12])
            .on_press(Message::FocusNodeIndex(index)),
        None => button(text("Focus in 3D Graph").size(11))
            .style(subtle_button_style)
            .padding([6, 12]),
    };
    let header = row![
        text(breadcrumb).size(13).color(ACCENT_LIGHT),
        Space::with_width(Length::Fill),
        text(format!(
            "lines {}-{} of {}",
            source.start_line,
            source.start_line + source.lines.len() as u64 - 1,
            source.total_lines
        ))
        .size(10)
        .color(TEXT_MUTED),
        focus_btn,
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let main_pane = column![
        container(header).padding([10, 14]),
        source_code_pane(source)
    ]
    .width(Length::Fill)
    .height(Length::Fill);
    row![main_pane, source_side_pane(app, &source.path)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub fn render_decisions_view(app: &App) -> Element<'_, Message> {
    let mut list = Column::new().spacing(6);
    for (index, doc) in app.adr_docs.iter().enumerate() {
        let active = app.selected_adr == Some(index);
        list = list.push(
            button(
                column![
                    text(&doc.title).size(12).color(TEXT_PRIMARY),
                    text(&doc.filename).size(10).color(TEXT_MUTED),
                ]
                .spacing(2),
            )
            .style(crate::theme::nav_button_style(active))
            .padding([8, 10])
            .width(Length::Fill)
            .on_press(Message::SelectAdr(index)),
        );
    }
    if app.adr_docs.is_empty() {
        list = list.push(
            text("No ADRs found under docs/decisions/ or docs/adr/.")
                .size(12)
                .color(TEXT_MUTED),
        );
    }
    let rail = container(scrollable(list).height(Length::Fill))
        .style(rail_style)
        .padding(12)
        .width(Length::Fixed(320.0))
        .height(Length::Fill);

    let body: Element<'_, Message> = match app.selected_adr.and_then(|i| app.adr_docs.get(i)) {
        Some(doc) => scrollable(
            text(&doc.content)
                .size(12)
                .font(Font::MONOSPACE)
                .color(TEXT_PRIMARY),
        )
        .height(Length::Fill)
        .into(),
        None => text("Select a decision record to read it.")
            .size(13)
            .color(TEXT_MUTED)
            .into(),
    };
    column![
        text("DECISIONS - ARCHITECTURE RECORDS")
            .size(12)
            .color(ACCENT_LIGHT),
        row![rail, container(body).padding(18).width(Length::Fill)].height(Length::Fill),
    ]
    .spacing(10)
    .padding(16)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
