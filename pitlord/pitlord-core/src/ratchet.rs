use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::PitlordError;
use crate::scan_model::{Disposition, Evidence, Finding, Severity};

pub const SCAN_RATCHET_VERSION: u32 = 1;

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
            });
        }
        let raw = fs::read_to_string(path)
            .map_err(|err| PitlordError::io(format!("read scan ratchet {}: {err}", path.display())))?;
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
        };
        let encoded = serde_json::to_string_pretty(&doc)
            .map_err(|err| PitlordError::io(format!("encode scan ratchet: {err}")))?;
        fs::write(path, format!("{encoded}\n"))
            .map_err(|err| PitlordError::io(format!("write scan ratchet {}: {err}", path.display())))
    }

    /// Evaluates `findings` against this ratchet and tightens in-memory ceilings:
    /// - Unseen findings become regressions (or are seeded when `seed_missing` is true).
    /// - Baselined metric-bearing findings regress if their measured metric exceeds the
    ///   recorded ceiling; they auto-tighten when the metric decreases (never raised).
    /// - Resolved findings (keys absent from `findings`) are pruned so fixed issues
    ///   cannot return without failing the gate.
    pub fn evaluate_and_ratchet(
        &mut self,
        findings: &[Finding],
        seed_missing: bool,
    ) -> ScanRatchetOutcome {
        let mut outcome = ScanRatchetOutcome::default();
        let mut live_ids = BTreeSet::new();

        for finding in findings {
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

        let stale: Vec<String> = self
            .entries
            .keys()
            .filter(|id| !live_ids.contains(*id))
            .cloned()
            .collect();
        for id in stale {
            self.entries.remove(&id);
            outcome.removed += 1;
        }

        outcome
    }
}

/// Extracts a deterministic comparable magnitude for metric-bearing Pitlord scan
/// detectors (`cyclomatic-complexity`, `dependency-knots`, `dependency-depth`,
/// `impact-blast-radius`, `hub-bottleneck`, `dependency-pressure`). Returns `None`
/// for discrete presence-only detectors (`boundary-bypass`, `swallowed-error`, etc.).
pub fn extract_finding_metric(finding: &Finding) -> Option<usize> {
    match finding.detector.as_str() {
        "cyclomatic-complexity" => {
            for ev in &finding.evidence {
                if let Some(val) = parse_key_value_usize(&ev.message, "cyclomatic_complexity=") {
                    return Some(val);
                }
            }
            first_number(&finding.summary)
        }
        "dependency-knots" => first_number(&finding.summary),
        "impact-blast-radius" => {
            for ev in &finding.evidence {
                if ev.kind == "transitive-dependents"
                    && let Some(val) = first_number(&ev.message)
                {
                    return Some(val);
                }
            }
            first_number(&finding.summary)
        }
        "dependency-depth" | "hub-bottleneck" | "dependency-pressure" => finding
            .evidence
            .iter()
            .filter_map(|ev| first_number(&ev.message))
            .max()
            .or_else(|| first_number(&finding.summary)),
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
