use iced::widget::{
    Column, Space, button, column, container, horizontal_rule, row, scrollable, text,
};
use iced::{Alignment, Element, Font, Length};

use crate::App;
use crate::Message;
use crate::labels::hint;
use crate::model::SourceFile;
use crate::theme::{
    self, card_style, primary_button_style, rail_style, severity_color, subtle_button_style,
};

const LINE_HEIGHT: f32 = 19.;
const READER: &str = "source-reader";
pub fn scroll_to_focus(file: &SourceFile) -> iced::Task<Message> {
    let row = file.focus_line.unwrap_or(1).saturating_sub(file.start_line);
    let y = row.saturating_sub(6) as f32 * LINE_HEIGHT;
    scrollable::scroll_to(
        scrollable::Id::new(READER),
        scrollable::AbsoluteOffset { x: 0., y },
    )
}

fn code_line<'a>(line_no: u64, content: &'a str, focused: bool) -> Element<'a, Message> {
    let gutter = text(format!("{line_no:>4}"))
        .size(13)
        .font(Font::MONOSPACE)
        .style(move |t| {
            if focused {
                theme::accent(t)
            } else {
                theme::muted(t)
            }
        })
        .width(Length::Fixed(46.0));
    let body = text(content)
        .size(13)
        .font(Font::MONOSPACE)
        .wrapping(text::Wrapping::None);
    let line_row = row![gutter, body]
        .spacing(8)
        .height(LINE_HEIGHT)
        .align_y(Alignment::Center);
    if focused {
        container(line_row)
            .style(|t| iced::widget::container::Style {
                background: Some(iced::Background::Color(theme::colors(t).hover)),
                ..Default::default()
            })
            .into()
    } else {
        line_row.into()
    }
}

fn source_code_pane<'a>(source: &'a SourceFile) -> Element<'a, Message> {
    let mut lines = Column::new();
    for (offset, content) in source.lines.iter().enumerate() {
        let line_no = source.start_line + offset as u64;
        lines = lines.push(code_line(
            line_no,
            content,
            source.focus_line == Some(line_no),
        ));
    }
    scrollable(lines)
        .id(scrollable::Id::new(READER))
        .direction(scrollable::Direction::Both {
            vertical: Default::default(),
            horizontal: Default::default(),
        })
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
        if count == 60 {
            col = col.push(text("First 60 symbols shown").size(12).style(theme::muted));
            break;
        }
        count += 1;
        let line_label = node.line.map(|l| format!("line {l}")).unwrap_or_default();
        col = col.push(
            button(
                row![
                    text(&node.name).size(12).width(Length::Fill),
                    text(format!("{} {line_label}", node.kind))
                        .size(11)
                        .style(theme::muted),
                ]
                .align_y(Alignment::Center),
            )
            .style(subtle_button_style)
            .padding([4, 8])
            .width(Length::Fill)
            .on_press(Message::OpenSource {
                path: path.to_owned(),
                line: node.line,
                node: Some(index),
            }),
        );
    }
    if count == 0 {
        col = col.push(
            text("No symbols for this file on the map.")
                .size(12)
                .style(theme::muted),
        );
    }
    col.into()
}

fn file_node_indices(app: &App, path: &str) -> std::collections::HashSet<usize> {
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
    let mut seen = std::collections::HashSet::new();
    let mut rows = Column::new().spacing(3);
    let mut count = 0usize;
    for edge in app
        .snapshot
        .graph
        .edges
        .iter()
        .filter(|edge| edge.is_call())
    {
        let (inside, outside) = if incoming {
            (edge.target, edge.source)
        } else {
            (edge.source, edge.target)
        };
        if !file_nodes.contains(&inside) || file_nodes.contains(&outside) || !seen.insert(outside) {
            continue;
        }
        if count == 25 {
            rows = rows.push(text("First 25 symbols shown").size(12).style(theme::muted));
            break;
        }
        let other = &app.snapshot.graph.nodes[outside];
        rows = rows.push(
            button(
                column![
                    text(&other.name).size(12),
                    text(&other.path).size(11).style(theme::muted),
                ]
                .spacing(1),
            )
            .style(subtle_button_style)
            .padding([4, 8])
            .width(Length::Fill)
            .on_press(Message::FocusNodeIndex(outside)),
        );
        count += 1;
    }
    if count == 0 {
        rows = rows.push(text("None on this map.").size(12).style(theme::muted));
    }
    rows.into()
}

fn source_finding_list<'a>(app: &'a App, path: &str) -> Element<'a, Message> {
    if app.snapshot.findings_error.is_some() {
        return text("Findings unavailable")
            .size(13)
            .style(theme::muted)
            .into();
    }
    let mut col = Column::new().spacing(4);
    let mut count = 0usize;
    for finding in &app.snapshot.findings {
        if finding.path != path {
            continue;
        }
        if count == 20 {
            col = col.push(text("First 20 findings shown").size(12).style(theme::muted));
            break;
        }
        col = col.push(
            container(
                column![
                    text(&finding.rule_id)
                        .size(11)
                        .color(severity_color(&finding.severity, app.skin.colors())),
                    crate::labels::finding_summary(finding, 12),
                ]
                .spacing(2),
            )
            .style(card_style)
            .padding(7)
            .width(Length::Fill),
        );
        count += 1;
    }
    if count == 0 {
        col = col.push(
            text("Clean — no findings on this file.")
                .size(12)
                .color(app.skin.colors().ok),
        );
    }
    col.into()
}

fn source_side_pane<'a>(app: &'a App, path: &str) -> Element<'a, Message> {
    let content = column![
        text("FILE SYMBOLS ON MAP").size(11).style(theme::accent),
        source_symbol_list(app, path),
        horizontal_rule(1),
        hint(text("CALLERS FROM OTHER FILES").size(11).style(theme::accent), "Distinct symbols outside this file that call something inside it. Includes possible calls."),
        source_call_list(app, path, true),
        horizontal_rule(1),
        hint(text("CALLED IN OTHER FILES").size(11).style(theme::accent), "Distinct symbols in other files called from this file. Includes possible calls."),
        source_call_list(app, path, false),
        horizontal_rule(1),
        text("PITLORD FINDINGS IN FILE").size(11).style(theme::accent),
        source_finding_list(app, path),
    ]
    .spacing(8);
    container(scrollable(content.padding(iced::Padding::default().right(14))).height(Length::Fill))
        .style(rail_style)
        .padding(12)
        .width(Length::Fixed(300.0))
        .height(Length::Fill)
        .into()
}

pub fn render_source_view(app: &App) -> Element<'_, Message> {
    if app.source_pending {
        return container(text(format!("{} Reading source…", app.spinner_glyph())))
            .padding(24)
            .into();
    }
    let Some(source) = &app.source else {
        let hint = match &app.source_error {
            Some(err) => format!("Source reader: {err}"),
            None => "Open a file from Arcana Map, Symbols or Pitlord.".to_owned(),
        };
        return container(text(hint).size(13).style(theme::muted))
            .padding(24)
            .width(Length::Fill)
            .into();
    };
    let breadcrumb = match source.focus_line {
        Some(line) => format!("{}:{line}", source.path),
        None => source.path.clone(),
    };
    let focus_btn = match app.source_node {
        Some(index) => button(text("Focus on map").size(12))
            .style(primary_button_style)
            .padding([6, 12])
            .on_press(Message::FocusNodeIndex(index)),
        None => button(text("Focus on map").size(12))
            .style(subtle_button_style)
            .padding([6, 12]),
    };
    let range = if source.lines.is_empty() {
        "Empty file".to_owned()
    } else {
        format!(
            "Lines {}–{} of {}",
            source.start_line,
            source.start_line + source.lines.len() as u64 - 1,
            source.total_lines
        )
    };
    let header = column![
        text(breadcrumb).size(13).style(theme::accent),
        row![
            hint(text(range).size(12).style(theme::muted),
                "The reader shows up to 400 lines near the requested location. The side panel covers the whole file."),
            Space::with_width(Length::Fill),
            focus_btn,
        ].spacing(8).align_y(Alignment::Center)
    ].spacing(4);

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
    for (index, doc) in app.snapshot.adrs.iter().enumerate() {
        let active = app.selected_adr == Some(index);
        list = list.push(
            button(
                column![
                    text(&doc.title).size(13),
                    text(&doc.filename).size(11).style(theme::muted),
                ]
                .spacing(2),
            )
            .style(crate::theme::nav_button_style(active))
            .padding([8, 10])
            .width(Length::Fill)
            .on_press(Message::SelectAdr(index)),
        );
    }
    if app.snapshot.adrs.is_empty() {
        list = list.push(
            text("No ADRs found under docs/decisions/ or docs/adr/.")
                .size(13)
                .style(theme::muted),
        );
    }
    let rail = container(scrollable(list).height(Length::Fill))
        .style(rail_style)
        .padding(12)
        .width(Length::Fixed(320.0))
        .height(Length::Fill);

    let body: Element<'_, Message> = match app.selected_adr.and_then(|i| app.snapshot.adrs.get(i)) {
        Some(doc) => scrollable(text(&doc.content).size(13).font(Font::MONOSPACE))
            .height(Length::Fill)
            .into(),
        None => text("Select a decision record to read it.")
            .size(13)
            .style(theme::muted)
            .into(),
    };
    column![row![rail, container(body).padding(18).width(Length::Fill)].height(Length::Fill),]
        .spacing(10)
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
