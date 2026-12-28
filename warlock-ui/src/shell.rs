use iced::widget::{Column, button, column, container, image, pick_list, row, scrollable, text};
use iced::{Alignment, ContentFit, Element, Length};

use crate::{
    App, Message, art,
    labels::{hint_at, number},
    model::ViewTab,
    theme::{self, DISPLAY, Skin},
};

pub fn rail(app: &App) -> Element<'_, Message> {
    let compact = app.window_size.height < 700.;
    let width = if app.window_size.width < 1000. {
        186.
    } else {
        218.
    };
    let hero = image(art::portrait(app.skin))
        .width(Length::Fill)
        .height(if compact { 92. } else { 142. })
        .content_fit(ContentFit::Cover);
    let mut menu = Column::new().spacing(if compact { 1. } else { 4. });
    for t in [
        ViewTab::Graph,
        ViewTab::Territories,
        ViewTab::Symbols,
        ViewTab::Source,
        ViewTab::Pitlord,
        ViewTab::Archivist,
        ViewTab::Decisions,
        ViewTab::Status,
    ] {
        if t == ViewTab::Pitlord {
            menu = menu.push(art::rule());
        }
        menu = menu.push(navigation(app, t, compact));
    }
    let picker = pick_list(Skin::ALL, Some(app.skin), Message::ThemeChanged)
        .width(Length::Fill)
        .text_size(14)
        .style(theme::dropdown)
        .menu_style(theme::menu)
        .padding([8, 11]);
    let chooser = container(column![text("THEME").size(11).style(theme::gold), picker].spacing(7))
        .padding([14, 16])
        .width(Length::Fill);
    let title = container(
        column![
            text("Warlock").font(DISPLAY).size(30).style(theme::gold),
            art::rule()
        ]
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .spacing(3),
    )
    .width(Length::Fill)
    .padding([8, 16]);
    container(
        column![
            hero,
            title,
            scrollable(container(menu).padding([0, 12]).width(Length::Fill)).height(Length::Fill),
            chooser
        ]
        .height(Length::Fill),
    )
    .style(theme::rail_style)
    .width(width)
    .height(Length::Fill)
    .into()
}

fn navigation_help(app: &App, t: ViewTab) -> &'static str {
    let s = &app.snapshot;
    match t {
        ViewTab::Graph => "Explore architecture, inspect symbols or model a change.",
        ViewTab::Territories => {
            "Path groups across the loaded graph, including groups outside the architecture view."
        }
        ViewTab::Symbols => {
            "All loaded nodes, including files, symbols and directories. Searches only narrow the list."
        }
        ViewTab::Source => "Read the last file opened from the map, symbol index or findings.",
        ViewTab::Pitlord if s.findings_error.is_some() => {
            "Pitlord unavailable. Check Status for the scan error."
        }
        ViewTab::Pitlord => {
            "Findings in the entire Pitlord scan, before selection or search filters."
        }
        ViewTab::Archivist if s.docs_error.is_some() => {
            "Documentation check unavailable. Check Status for details."
        }
        ViewTab::Archivist => "Documentation diagnostics from the full Archivist check.",
        ViewTab::Decisions => "Architecture decision records loaded from this repository.",
        ViewTab::Status => "Workspace warnings, including tool and snapshot errors.",
    }
}

fn navigation(app: &App, t: ViewTab, compact: bool) -> Element<'_, Message> {
    let s = &app.snapshot;
    let (label, count) = match t {
        ViewTab::Graph => ("Arcana Map", None),
        ViewTab::Territories => ("Territories", Some(s.graph.territories.len())),
        ViewTab::Symbols => ("Symbols", Some(s.graph.nodes.len())),
        ViewTab::Source => ("Source", None),
        ViewTab::Pitlord => (
            "Pitlord",
            s.findings_error.is_none().then_some(s.findings.len()),
        ),
        ViewTab::Archivist => ("Archivist", s.docs_error.is_none().then_some(s.docs.len())),
        ViewTab::Decisions => ("Decisions", Some(s.adrs.len())),
        ViewTab::Status => ("Status", Some(s.warnings.len()).filter(|n| *n > 0)),
    };
    let selected = t == app.active_tab;
    let mut body = row![art::icon(t), text(label).size(14).width(Length::Fill)]
        .spacing(10)
        .align_y(Alignment::Center);
    if let Some(count) = count.filter(|_| !app.busy) {
        let mut badge = text(number(count)).size(12);
        if t == ViewTab::Status {
            badge = badge.color(app.skin.colors().warn);
        }
        body = body.push(badge);
    }
    hint_at(
        button(body)
            .padding([if compact { 6 } else { 10 }, 10])
            .style(theme::nav_button_style(selected))
            .on_press(Message::SelectTab(t))
            .width(Length::Fill),
        navigation_help(app, t),
        iced::widget::tooltip::Position::Right,
    )
}

fn title(tab: ViewTab) -> &'static str {
    match tab {
        ViewTab::Graph => "Arcana Map",
        ViewTab::Territories => "Territories",
        ViewTab::Symbols => "Symbol Index",
        ViewTab::Source => "Source Reader",
        ViewTab::Pitlord => "Pitlord Findings",
        ViewTab::Archivist => "Archivist",
        ViewTab::Decisions => "Decisions",
        ViewTab::Status => "Workspace Status",
    }
}
pub fn heading(app: &App) -> Element<'_, Message> {
    let title = title(app.active_tab);
    let repo = app
        .config
        .repo
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Repository");
    let status = app.status_message.lines().next().unwrap_or("");
    let status = crate::graph_canvas::short(status, 52);
    let status = if app.busy {
        format!(
            "{} {status}{}",
            app.spinner_glyph(),
            app.busy_elapsed_suffix()
        )
    } else {
        status.to_owned()
    };
    let c = app.skin.colors();
    let ink = if app.busy {
        c.accent
    } else if !app.snapshot.warnings.is_empty() || status.starts_with("Scan failed") {
        c.warn
    } else {
        c.muted
    };
    let mode = if app.busy {
        format!("{} Working…", app.spinner_glyph())
    } else if app.snapshot.needs_init {
        "Initialize repository".to_owned()
    } else {
        "Scan repository".to_owned()
    };
    let scan = button(text(mode).size(13))
        .padding([9, 16])
        .style(theme::primary_button_style)
        .on_press_maybe((!app.busy).then_some(Message::ScanRequested));
    let refresh = button(text("Refresh").size(13))
        .padding([9, 14])
        .style(theme::subtle_button_style)
        .on_press_maybe((!app.busy).then_some(Message::RefreshRequested));
    let name = crate::graph_canvas::short(repo, 32);
    let mut line = row![text(name).size(13).style(theme::accent)]
        .align_y(Alignment::Center)
        .spacing(9);
    if app.window_size.width > 1000.
        || app.busy
        || !app.snapshot.warnings.is_empty()
        || status.starts_with("Scan failed")
    {
        line = line
            .push(text("·").style(theme::muted))
            .push(text(status).size(12).color(ink));
    }
    let info = column![text(title).size(25).font(DISPLAY).style(theme::gold), line]
        .spacing(3)
        .width(Length::Fill);
    container(
        row![info,
            hint_at(refresh, "Reload the published snapshot and checks. This resets selections and map filters.", iced::widget::tooltip::Position::Bottom),
            hint_at(scan, "Index the current source and rebuild the local graph. This resets selections and map filters.", iced::widget::tooltip::Position::Bottom)
        ]
            .spacing(10)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([13, 20])
    .style(theme::rail_style)
    .into()
}
