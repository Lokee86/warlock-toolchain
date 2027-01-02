use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::PitlordError;
use crate::scan_model::{Disposition, Evidence, Finding, Scope, Severity, finding_id};

pub const SCAN_RATCHET_VERSION: u32 = 1;
const DETECTOR_DEPENDENCY_KNOTS: &str = "dependency-knots";

/// A directed file dependency (`from -> to`) participating in a strongly
/// connected dependency knot. Paths are repository-relative POSIX paths.
#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CyclicEdge {
    pub from: String,
    pub to: String,
}

impl CyclicEdge {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanRatchetEntry {
    pub detector: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub symbol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<usize>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanRatchet {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, ScanRatchetEntry>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dependency_knots_tracked: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub dependency_knot_edges: BTreeSet<CyclicEdge>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ScanRatchetOutcome {
    pub regressions: Vec<Finding>,
    pub suppressed: usize,
    pub added: usize,
    pub tightened: usize,
    pub removed: usize,
}

impl ScanRatchetOutcome {
    pub fn changed(&self) -> bool {
        self.added > 0 || self.tightened > 0 || self.removed > 0
    }
}

impl ScanRatchet {
    pub fn load(path: &Path) -> Result<Self, PitlordError> {
        if !path.exists() {
            return Ok(Self {
                version: SCAN_RATCHET_VERSION,
                entries: BTreeMap::new(),
                dependency_knots_tracked: false,
                dependency_knot_edges: BTreeSet::new(),
            });
        }
        let raw = fs::read_to_string(path).map_err(|err| {
            PitlordError::io(format!("read scan ratchet {}: {err}", path.display()))
        })?;
        let mut doc: Self = serde_json::from_str(&raw).map_err(|err| {
            PitlordError::policy(format!("parse scan ratchet {}: {err}", path.display()))
        })?;
        if doc.version == 0 {
            doc.version = SCAN_RATCHET_VERSION;
        }
        if doc.version != SCAN_RATCHET_VERSION {
            return Err(PitlordError::policy(format!(
                "unsupported scan ratchet version {}",
                doc.version
            )));
        }
        Ok(doc)
    }

    pub fn save(&self, path: &Path) -> Result<(), PitlordError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|err| {
                PitlordError::io(format!(
                    "create scan ratchet directory {}: {err}",
                    parent.display()
                ))
            })?;
        }
        let doc = Self {
            version: SCAN_RATCHET_VERSION,
            entries: self.entries.clone(),
            dependency_knots_tracked: self.dependency_knots_tracked,
            dependency_knot_edges: self.dependency_knot_edges.clone(),
        };
        let encoded = serde_json::to_string_pretty(&doc)
            .map_err(|err| PitlordError::io(format!("encode scan ratchet: {err}")))?;
        fs::write(path, format!("{encoded}\n")).map_err(|err| {
            PitlordError::io(format!("write scan ratchet {}: {err}", path.display()))
        })
    }

    /// Evaluates `findings` against this ratchet without separate cyclic-edge sets.
    /// Prefer [`Self::evaluate_and_ratchet_with_knots`] when `dependency-knots` is active.
    pub fn evaluate_and_ratchet(
        &mut self,
        findings: &[Finding],
        seed_missing: bool,
    ) -> ScanRatchetOutcome {
        self.evaluate_and_ratchet_with_knots(findings, None, seed_missing)
            .expect("non-knot evaluation cannot fail with legacy knot error")
    }

    /// Evaluates `findings` and optional complete `dependency-knots` cyclic edge set:
    /// - For `dependency-knots` (when `knot_edges` is `Some`): compares the complete
    ///   directed cyclic edge set (`candidate - base` = regressions; `base - candidate` =
    ///   tightening) independently of the detector's top-20 display limit.
    /// - Rejects legacy v0.5.2 component-ID knot entries on non-seed checks with an
    ///   explicit re-seed error while preserving unrelated detector entries.
    /// - For all other detectors: compares finding IDs and numeric ceilings.
    pub fn evaluate_and_ratchet_with_knots(
        &mut self,
        findings: &[Finding],
        knot_edges: Option<&BTreeSet<CyclicEdge>>,
        seed_missing: bool,
    ) -> Result<ScanRatchetOutcome, PitlordError> {
        self.evaluate_scoped(findings, knot_edges, seed_missing, |_| true)
    }

    /// Missing evidence is a resolution only inside the completed scan scope.
    pub fn evaluate_scoped(
        &mut self,
        findings: &[Finding],
        knot_edges: Option<&BTreeSet<CyclicEdge>>,
        seed_missing: bool,
        covered: impl Fn(&ScanRatchetEntry) -> bool,
    ) -> Result<ScanRatchetOutcome, PitlordError> {
        let mut outcome = ScanRatchetOutcome::default();
        let mut live_ids = BTreeSet::new();

        if let Some(candidate_edges) = knot_edges {
            let has_legacy_knot_entries = self
                .entries
                .values()
                .any(|entry| entry.detector == DETECTOR_DEPENDENCY_KNOTS);
            if has_legacy_knot_entries && !seed_missing {
                return Err(PitlordError::policy(
                    "scan ratchet contains legacy dependency-knots entries without cyclic edges; \
                     re-seed the ratchet from the trusted base with --ratchet-seed (unrelated detector entries will be preserved)",
                ));
            }
            if seed_missing && has_legacy_knot_entries {
                let before = self.entries.len();
                self.entries
                    .retain(|_, entry| entry.detector != DETECTOR_DEPENDENCY_KNOTS);
                outcome.removed += before.saturating_sub(self.entries.len());
                // A knot-only migration has no evidence to prune other detectors.
                live_ids.extend(self.entries.keys().cloned());
            }

            let knot_finding_count = findings
                .iter()
                .filter(|f| f.detector == DETECTOR_DEPENDENCY_KNOTS)
                .count();

            if seed_missing {
                let additions = candidate_edges
                    .difference(&self.dependency_knot_edges)
                    .count();
                let removals = self
                    .dependency_knot_edges
                    .difference(candidate_edges)
                    .count();
                let newly_tracked = !self.dependency_knots_tracked;
                self.dependency_knots_tracked = true;
                self.dependency_knot_edges = candidate_edges.clone();
                outcome.added += additions + usize::from(newly_tracked && additions == 0);
                outcome.removed += removals;
                outcome.suppressed += knot_finding_count;
            } else {
                let additions: Vec<&CyclicEdge> = candidate_edges
                    .difference(&self.dependency_knot_edges)
                    .collect();
                let removals_count = self
                    .dependency_knot_edges
                    .difference(candidate_edges)
                    .count();

                if !additions.is_empty() {
                    let base_nodes: BTreeSet<&str> = self
                        .dependency_knot_edges
                        .iter()
                        .flat_map(|e| [e.from.as_str(), e.to.as_str()])
                        .collect();
                    let total_added = additions.len();
                    for edge in additions {
                        let both_in_base = base_nodes.contains(edge.from.as_str())
                            && base_nodes.contains(edge.to.as_str());
                        let kind_note = if both_in_base {
                            "newly cyclic dependency between files already in base knots"
                        } else {
                            "new cyclic file dependency"
                        };
                        let key = format!("{}\x00{}", edge.from, edge.to);
                        outcome.regressions.push(Finding {
                            id: finding_id(DETECTOR_DEPENDENCY_KNOTS, &key),
                            rule_id: DETECTOR_DEPENDENCY_KNOTS.to_owned(),
                            analyzer: DETECTOR_DEPENDENCY_KNOTS.to_owned(),
                            detector: DETECTOR_DEPENDENCY_KNOTS.to_owned(),
                            language: String::new(),
                            category: "architecture".to_owned(),
                            disposition: Disposition::Guard,
                            severity: Severity::High,
                            scope: Scope {
                                kind: "dependency-edge".to_owned(),
                                id: String::new(),
                                path: edge.from.clone(),
                                name: format!("{} -> {}", edge.from, edge.to),
                            },
                            location: None,
                            summary: format!(
                                "new cyclic file dependency: {} -> {}",
                                edge.from, edge.to
                            ),
                            rationale: "Every directed dependency inside a strongly connected component allows changes to circulate through the cycle; the ratchet rejects any addition to the cyclic edge set.".to_owned(),
                            evidence: vec![
                                Evidence {
                                    kind: "cyclic-edge-added".to_owned(),
                                    message: format!("{kind_note}: {} -> {}", edge.from, edge.to),
                                },
                                Evidence {
                                    kind: "cyclic-edge-regression-count".to_owned(),
                                    message: format!(
                                        "{total_added} added cyclic file dependencies (base={}, candidate={})",
                                        self.dependency_knot_edges.len(),
                                        candidate_edges.len()
                                    ),
                                },
                            ],
                            required_outcome: format!(
                                "Remove or break the cyclic dependency {} -> {} so no new cyclic edges enter the dependency graph.",
                                edge.from, edge.to
                            ),
                            recommended_action: "Break the return path or route the dependency through an acyclic boundary.".to_owned(),
                            suggested_fix: None,
                        });
                    }
                } else {
                    outcome.suppressed += knot_finding_count;
                    if removals_count > 0 || !self.dependency_knots_tracked {
                        self.dependency_knots_tracked = true;
                        self.dependency_knot_edges = candidate_edges.clone();
                        outcome.tightened += removals_count;
                        outcome.removed += removals_count;
                    }
                }
            }
        }

        // Evaluate all non-knot findings (or all findings when knot_edges is None).
        for finding in findings {
            if knot_edges.is_some() && finding.detector == DETECTOR_DEPENDENCY_KNOTS {
                continue;
            }
            live_ids.insert(finding.id.clone());
            let measured = extract_finding_metric(finding);

            if let Some(entry) = self.entries.get_mut(&finding.id) {
                match (entry.metric, measured) {
                    (Some(ceiling), Some(current)) if current > ceiling => {
                        let mut reg = finding.clone();
                        reg.disposition = Disposition::Guard;
                        if reg.severity.rank() < Severity::High.rank() {
                            reg.severity = Severity::High;
                        }
                        reg.evidence.push(Evidence {
                            kind: "scan-ratchet-regression".to_owned(),
                            message: format!(
                                "metric regressed above ratcheted ceiling: measured={current}, ceiling={ceiling}"
                            ),
                        });
                        outcome.regressions.push(reg);
                    }
                    (Some(ceiling), Some(current)) if current < ceiling => {
                        entry.metric = Some(current);
                        outcome.tightened += 1;
                        outcome.suppressed += 1;
                    }
                    _ => {
                        outcome.suppressed += 1;
                    }
                }
            } else if seed_missing {
                self.entries.insert(
                    finding.id.clone(),
                    ScanRatchetEntry {
                        detector: finding.detector.clone(),
                        path: finding.scope.path.clone(),
                        symbol: finding.scope.name.clone(),
                        metric: measured,
                    },
                );
                outcome.added += 1;
                outcome.suppressed += 1;
            } else {
                let mut reg = finding.clone();
                reg.disposition = Disposition::Guard;
                outcome.regressions.push(reg);
            }
        }

        let before = self.entries.len();
        self.entries
            .retain(|id, entry| live_ids.contains(id) || !covered(entry));
        outcome.removed += before - self.entries.len();

        Ok(outcome)
    }
}

/// Extracts a deterministic comparable magnitude for metric-bearing Pitlord scan
/// detectors (`cyclomatic-complexity`, `dependency-knots`, `dependency-depth`,
/// `impact-blast-radius`, `hub-bottleneck`, `dependency-pressure`). Returns `None`
/// for discrete presence-only detectors (`boundary-bypass`, `swallowed-error`, etc.).
pub fn extract_finding_metric(finding: &Finding) -> Option<usize> {
    let count = |kind: &str| {
        finding
            .evidence
            .iter()
            .find(|ev| ev.kind == kind)
            .and_then(|ev| first_number(&ev.message))
    };
    match finding.detector.as_str() {
        "cyclomatic-complexity" => {
            for ev in &finding.evidence {
                if let Some(val) = parse_key_value_usize(&ev.message, "cyclomatic_complexity=") {
                    return Some(val);
                }
            }
            first_number(&finding.summary)
        }
        "dependency-knots" | "dependency-depth" => first_number(&finding.summary),
        "impact-blast-radius" => count("transitive-dependents")
            .or_else(|| count("direct-fan-in"))
            .or_else(|| first_number(&finding.summary)),
        "hub-bottleneck" => count("incoming-degree"),
        "dependency-pressure" => count("fan-out"),
        _ => None,
    }
}

fn parse_key_value_usize(text: &str, key: &str) -> Option<usize> {
    let idx = text.find(key)?;
    let rest = &text[idx + key.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn first_number(text: &str) -> Option<usize> {
    let mut digits = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty() {
            break;
        }
    }
    digits.parse().ok()
}
