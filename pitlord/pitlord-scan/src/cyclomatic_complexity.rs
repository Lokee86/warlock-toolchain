use std::path::Path;

use pitlord_core::{
    ComplexityMeasurement, ComplexityRatchet, Disposition, Evidence, Finding, Graph, PitlordError,
    RatchetDecision, Scope, Severity, SourceSpan, finding_id, is_ignored_function,
    matches_wildcard, measure_graph_complexity,
};

use crate::analyzer::{Analyzer, AnalyzerContext, AnalyzerMetadata};

pub const DETECTOR_CYCLOMATIC_COMPLEXITY: &str = "cyclomatic-complexity";
pub const DEFAULT_CC_WARN_THRESHOLD: usize = 15;
pub const DEFAULT_CC_ERROR_THRESHOLD: usize = 25;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CyclomaticComplexityConfig {
    pub warn_threshold: usize,
    pub error_threshold: usize,
    pub exclude_paths: Vec<String>,
    pub ignore_functions: Vec<String>,
}

impl Default for CyclomaticComplexityConfig {
    fn default() -> Self {
        Self {
            warn_threshold: DEFAULT_CC_WARN_THRESHOLD,
            error_threshold: DEFAULT_CC_ERROR_THRESHOLD,
            exclude_paths: Vec::new(),
            ignore_functions: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct CyclomaticComplexityAnalyzer {
    pub config: CyclomaticComplexityConfig,
}

impl Analyzer for CyclomaticComplexityAnalyzer {
    fn metadata(&self) -> AnalyzerMetadata {
        AnalyzerMetadata {
            id: DETECTOR_CYCLOMATIC_COMPLEXITY.to_owned(),
            category: "complexity".to_owned(),
            language: String::new(),
            requires_graph: true,
            requires_prepared_graph: false,
            capabilities: Vec::new(),
        }
    }

    fn analyze(&self, ctx: &AnalyzerContext<'_>) -> Result<Vec<Finding>, PitlordError> {
        Ok(detect_cyclomatic_complexity(
            ctx.graph,
            ctx.repo_root,
            ctx.path_prefix,
            &self.config,
            None,
        ))
    }
}

pub fn detect_cyclomatic_complexity(
    graph: &Graph,
    repo_root: &Path,
    path_prefix: &str,
    config: &CyclomaticComplexityConfig,
    ratchet: Option<&ComplexityRatchet>,
) -> Vec<Finding> {
    let measurements = measure_graph_complexity(graph, repo_root, path_prefix);
    evaluate_measurements(&measurements, config, ratchet)
}

pub fn evaluate_measurements(
    measurements: &[ComplexityMeasurement],
    config: &CyclomaticComplexityConfig,
    ratchet: Option<&ComplexityRatchet>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let warn_limit = config.warn_threshold.max(1);
    let err_limit = config.error_threshold.max(warn_limit);

    for m in measurements {
        if is_excluded_path(&m.path, &config.exclude_paths) {
            continue;
        }
        if is_ignored_function(m, &config.ignore_functions) {
            continue;
        }

        if let Some(ratchet_doc) = ratchet {
            match ratchet_doc.evaluate_entry(&m.key(), m.complexity, err_limit) {
                RatchetDecision::WithinRatchet { .. } => continue,
                RatchetDecision::Regressed { ceiling, measured } => {
                    findings.push(build_finding(
                        m,
                        Severity::High,
                        format!(
                            "function `{}` cyclomatic complexity regressed from ratcheted ceiling {ceiling} to {measured}",
                            m.symbol
                        ),
                        format!(
                            "cyclomatic_complexity={measured} (ratchet_ceiling={ceiling}, decision_points={})",
                            m.decision_points
                        ),
                    ));
                    continue;
                }
                RatchetDecision::ExceededNew {
                    max_complexity,
                    measured,
                } => {
                    findings.push(build_finding(
                        m,
                        Severity::High,
                        format!(
                            "function `{}` has cyclomatic complexity {measured} (exceeds max {max_complexity})",
                            m.symbol
                        ),
                        format!(
                            "cyclomatic_complexity={measured} (max_complexity={max_complexity}, decision_points={})",
                            m.decision_points
                        ),
                    ));
                    continue;
                }
                RatchetDecision::Pass => {}
            }
        }

        if m.complexity > err_limit {
            findings.push(build_finding(
                m,
                Severity::High,
                format!(
                    "function `{}` has cyclomatic complexity {} (exceeds error threshold {err_limit})",
                    m.symbol, m.complexity
                ),
                format!(
                    "cyclomatic_complexity={} (error_threshold={err_limit}, decision_points={})",
                    m.complexity, m.decision_points
                ),
            ));
        } else if m.complexity > warn_limit {
            findings.push(build_finding(
                m,
                Severity::Warning,
                format!(
                    "function `{}` has cyclomatic complexity {} (exceeds warning threshold {warn_limit})",
                    m.symbol, m.complexity
                ),
                format!(
                    "cyclomatic_complexity={} (warn_threshold={warn_limit}, decision_points={})",
                    m.complexity, m.decision_points
                ),
            ));
        }
    }

    findings
}

fn is_excluded_path(path: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pat| {
        let pat = pat.trim().trim_end_matches('/');
        !pat.is_empty()
            && (pat == "."
                || path == pat
                || path.starts_with(&format!("{pat}/"))
                || matches_wildcard(pat, path))
    })
}

fn build_finding(
    m: &ComplexityMeasurement,
    severity: Severity,
    summary: String,
    evidence_msg: String,
) -> Finding {
    let key = format!("{}#{}", m.path, m.qualified_name);
    let scope = Scope {
        kind: "function".to_owned(),
        id: m.qualified_name.clone(),
        path: m.path.clone(),
        name: m.symbol.clone(),
    };
    let location = Some(SourceSpan {
        path: m.path.clone(),
        start_line: m.start_line,
        start_column: 1,
        end_line: m.end_line,
        end_column: 1,
    });
    Finding {
        id: finding_id(DETECTOR_CYCLOMATIC_COMPLEXITY, &key),
        rule_id: DETECTOR_CYCLOMATIC_COMPLEXITY.to_owned(),
        analyzer: DETECTOR_CYCLOMATIC_COMPLEXITY.to_owned(),
        detector: DETECTOR_CYCLOMATIC_COMPLEXITY.to_owned(),
        language: String::new(),
        category: "complexity".to_owned(),
        disposition: Disposition::Advisory,
        severity,
        scope,
        location,
        summary,
        rationale: "High cyclomatic complexity increases branch combinations, defect risk, and maintenance cost.".to_owned(),
        evidence: vec![Evidence {
            kind: "cyclomatic-complexity".to_owned(),
            message: evidence_msg,
        }],
        required_outcome: "Reduce branching complexity below the configured threshold or ratchet ceiling.".to_owned(),
        recommended_action: "Extract cohesive helper functions, flatten guard clauses, or simplify nested conditionals.".to_owned(),
        suggested_fix: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_named_methods_get_independent_findings_and_root_exclusions_apply() {
        let method = |owner: &str| ComplexityMeasurement {
            path: "src/lib.rs".into(),
            symbol: "parse".into(),
            qualified_name: format!("{owner}::parse"),
            start_line: 1,
            end_line: 8,
            complexity: 27,
            decision_points: 26,
        };
        let methods = [method("Header"), method("Body")];
        let mut cfg = CyclomaticComplexityConfig::default();
        let findings = evaluate_measurements(&methods, &cfg, None);
        assert_eq!(findings.len(), 2);
        assert!(
            findings
                .iter()
                .all(|f| f.severity == Severity::High && f.disposition == Disposition::Advisory)
        );
        assert_ne!(findings[0].id, findings[1].id);
        cfg.exclude_paths.push(".".into());
        assert!(evaluate_measurements(&methods, &cfg, None).is_empty());
    }
}
