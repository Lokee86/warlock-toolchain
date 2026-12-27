//! Consistent count labels and optional, theme-aware explanations.
use crate::{Message, theme};
use iced::Element;
use iced::widget::{container, text, tooltip};

/// Group totals, but leave line numbers, versions and identifiers intact.
pub fn number(n: usize) -> String {
    let mut digits = n.to_string();
    for i in (1..digits.len()).rev().skip(2).step_by(3) {
        digits.insert(i, ',');
    }
    digits
}

pub fn quantity(n: usize, unit: &str) -> String {
    format!("{} {unit}{}", number(n), if n == 1 { "" } else { "s" })
}

pub fn hint<'a>(
    widget: impl Into<Element<'a, Message>>,
    help: impl Into<String>,
) -> Element<'a, Message> {
    hint_at(widget, help, tooltip::Position::Top)
}

pub fn hint_at<'a>(
    widget: impl Into<Element<'a, Message>>,
    help: impl Into<String>,
    position: tooltip::Position,
) -> Element<'a, Message> {
    tooltip(
        widget,
        container(text(help.into()).size(13)).max_width(260),
        position,
    )
    .gap(6)
    .padding(10)
    .style(theme::selected_card_style)
    .into()
}

/// Give the same reading of a finding in the scan, source and inspector.
pub fn finding_summary(finding: &crate::model::PitlordFinding, size: u16) -> Element<'_, Message> {
    let summary = text(&finding.summary).size(size);
    let help = match finding.rule_id.as_str() {
        "cyclomatic-complexity" => {
            "Complexity starts at one and rises with decisions in this function. Compare the score with the rule’s warning threshold."
        }
        "impact-blast-radius" => {
            "Dependents are other production files that rely on this file. A direct count covers one step. The percentage compares it with peer files in this scan. The trigger is the rule’s cutoff."
        }
        "dependency-pressure" => {
            "Outgoing dependencies count other files this file uses. Pitlord compares that count with active peer files."
        }
        "hub-bottleneck" => {
            "Incoming dependencies are files using this file. Outgoing dependencies are files it uses. A hub has many connections in both directions."
        }
        _ => return summary.into(),
    };
    hint(summary, help)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_digits_and_names_units() {
        assert_eq!(quantity(0, "node"), "0 nodes");
        assert_eq!(quantity(1, "finding"), "1 finding");
        assert_eq!(number(999), "999");
        assert_eq!(quantity(1_000, "method"), "1,000 methods");
        assert_eq!(number(124_189), "124,189");
        assert_eq!(number(1_234_567), "1,234,567");
    }
}
