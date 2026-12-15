use std::collections::BTreeMap;
use std::path::Path;

use pitlord_core::{
    ComplexityMeasurement, ComplexityRatchet, Graph, Node, RatchetDecision, Span,
    is_ignored_function, matches_wildcard, measure_graph_complexity,
};

use crate::model::{Area, Diagnostic, Evidence, Rule};

pub fn evaluate_complexity_rule(
    rule: &Rule,
    areas: &BTreeMap<String, Area>,
    graph: &Graph,
    repository_root: &Path,
) -> Option<Diagnostic> {
    let max_cc = rule.max_complexity.max(1);
    let warn_cc = rule.warn_complexity;
    let all_measurements = measure_graph_complexity(graph, repository_root, "");

    let scoped: Vec<ComplexityMeasurement> = all_measurements
        .into_iter()
        .filter(|m| matches_rule_scope(m, rule, areas))
        .filter(|m| !is_ignored_function(m, &rule.ignore_functions))
        .collect();

    let ratchet_path = (!rule.ratchet_file.is_empty()).then(|| repository_root.join(&rule.ratchet_file));
    let mut ratchet = ratchet_path
        .as_deref()
        .and_then(|p| ComplexityRatchet::load(p).ok());

    let mut error_evidence = Vec::new();
    let mut warn_evidence = Vec::new();

    for m in &scoped {
        if let Some(ref doc) = ratchet {
            match doc.evaluate_entry(&m.key(), m.complexity, max_cc) {
                RatchetDecision::WithinRatchet { .. } => continue,
                RatchetDecision::Regressed { ceiling, measured } => {
                    error_evidence.push(make_evidence(
                        m,
                        format!(
                            "complexity-ratchet-regression: {} (measured {measured} > ratcheted ceiling {ceiling})",
                            m.key()
                        ),
                    ));
                    continue;
                }
                RatchetDecision::ExceededNew {
                    max_complexity,
                    measured,
                } => {
                    error_evidence.push(make_evidence(
                        m,
                        format!(
                            "complexity-exceeded: {} (measured {measured} > max {max_complexity})",
                            m.key()
                        ),
                    ));
                    continue;
                }
                RatchetDecision::Pass => {}
            }
        } else if m.complexity > max_cc {
            error_evidence.push(make_evidence(
                m,
                format!(
                    "complexity-exceeded: {} (measured {} > max {max_cc})",
                    m.key(),
                    m.complexity
                ),
            ));
            continue;
        }

        if warn_cc > 0 && m.complexity > warn_cc && m.complexity <= max_cc {
            warn_evidence.push(make_evidence(
                m,
                format!(
                    "complexity-warning: {} (measured {} > warn {warn_cc})",
                    m.key(),
                    m.complexity
                ),
            ));
        }
    }

    // Auto-tighten ratchet ceilings when requested and zero regressions occurred.
    if rule.ratchet_tighten
        && error_evidence.is_empty()
        && let (Some(path), Some(doc)) = (ratchet_path.as_deref(), ratchet.as_mut())
    {
        let update = doc.ratchet(&scoped, max_cc, false);
        if update.changed() && update.regressed.is_empty() {
            let _ = doc.save(path);
        }
    }

    if !error_evidence.is_empty() {
        let severity = if rule.severity.is_empty() {
            "error".to_owned()
        } else {
            rule.severity.clone()
        };
        let message = if rule.message.is_empty() {
            format!(
                "cyclomatic complexity exceeded policy limit ({max_cc}) in {} function(s)",
                error_evidence.len()
            )
        } else {
            rule.message.clone()
        };
        return Some(Diagnostic {
            rule_id: rule.id.clone(),
            message,
            severity,
            evidence: error_evidence,
        });
    }

    if !warn_evidence.is_empty() {
        let message = if rule.message.is_empty() {
            format!(
                "cyclomatic complexity exceeded warning threshold ({warn_cc}) in {} function(s)",
                warn_evidence.len()
            )
        } else {
            rule.message.clone()
        };
        return Some(Diagnostic {
            rule_id: rule.id.clone(),
            message,
            severity: "warning".to_owned(),
            evidence: warn_evidence,
        });
    }

    None
}

fn matches_rule_scope(
    m: &ComplexityMeasurement,
    rule: &Rule,
    areas: &BTreeMap<String, Area>,
) -> bool {
    if is_path_match(&m.path, &rule.exclude_paths) {
        return false;
    }

    let has_area_filter = !rule.areas.is_empty();
    let has_include_filter = !rule.include_paths.is_empty();
    if !has_area_filter && !has_include_filter {
        return true;
    }

    let area_ok = has_area_filter
        && rule.areas.iter().any(|area_id| {
            areas.get(area_id).is_some_and(|area| {
                is_path_match(&m.path, &area.paths) && !is_path_match(&m.path, &area.exclude_paths)
            })
        });
    let include_ok = has_include_filter && is_path_match(&m.path, &rule.include_paths);
    area_ok || include_ok
}

fn is_path_match(path: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pat| {
        let pat = pat.trim().trim_end_matches('/');
        !pat.is_empty()
            && (path == pat
                || path.starts_with(&format!("{pat}/"))
                || matches_wildcard(pat, path))
    })
}

fn make_evidence(m: &ComplexityMeasurement, issue: String) -> Evidence {
    Evidence {
        issue,
        source: Node {
            node_id: 0,
            key: m.key(),
            identity: m.qualified_name.clone(),
            kind: "function".to_owned(),
            path: m.path.clone(),
            name: m.symbol.clone(),
            span: Some(Span {
                path: m.path.clone(),
                start_line: m.start_line,
                start_column: 1,
                end_line: m.end_line,
                end_column: 1,
            }),
        },
        relation: String::new(),
        target: None,
        areas: Vec::new(),
        source_area: String::new(),
        target_area: String::new(),
    }
}
