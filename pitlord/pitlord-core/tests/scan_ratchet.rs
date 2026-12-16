use std::fs;

use pitlord_core::{
    Disposition, Evidence, Finding, ScanRatchet, Scope, Severity, extract_finding_metric,
};

fn make_finding(id: &str, detector: &str, summary: &str, evidence: Vec<(&str, &str)>) -> Finding {
    Finding {
        id: id.to_owned(),
        rule_id: detector.to_owned(),
        analyzer: detector.to_owned(),
        detector: detector.to_owned(),
        language: "rust".to_owned(),
        category: "architecture".to_owned(),
        disposition: Disposition::Advisory,
        severity: Severity::Warning,
        scope: Scope {
            kind: "file".to_owned(),
            id: id.to_owned(),
            path: "src/lib.rs".to_owned(),
            name: id.to_owned(),
        },
        location: None,
        summary: summary.to_owned(),
        rationale: String::new(),
        evidence: evidence
            .into_iter()
            .map(|(k, m)| Evidence {
                kind: k.to_owned(),
                message: m.to_owned(),
            })
            .collect(),
        required_outcome: String::new(),
        recommended_action: String::new(),
        suggested_fix: None,
    }
}

#[test]
fn extracts_metrics_and_ratchets_all_pitlord_scan_detectors() {
    let knot3 = make_finding(
        "knot-1",
        "dependency-knots",
        "3 files form a cyclic dependency knot",
        vec![],
    );
    let blast10 = make_finding(
        "blast-1",
        "impact-blast-radius",
        "Broad transitive blast radius",
        vec![("transitive-dependents", "10 transitive dependents")],
    );
    let bypass = make_finding(
        "bypass-1",
        "boundary-bypass",
        "Direct route bypasses gateway",
        vec![],
    );
    let cc18 = make_finding(
        "cc-1",
        "cyclomatic-complexity",
        "function `parse` has cyclomatic complexity 18",
        vec![("cyclomatic-complexity", "cyclomatic_complexity=18 (warn=15)")],
    );

    assert_eq!(extract_finding_metric(&knot3), Some(3));
    assert_eq!(extract_finding_metric(&blast10), Some(10));
    assert_eq!(extract_finding_metric(&bypass), None);
    assert_eq!(extract_finding_metric(&cc18), Some(18));

    // 1. Seed initial legacy findings.
    let dir = std::env::temp_dir().join(format!("pitlord-scan-ratchet-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ratchet_path = dir.join("scan-ratchet.json");

    let mut ratchet = ScanRatchet::load(&ratchet_path).unwrap();
    let seeded = ratchet.evaluate_and_ratchet(&[knot3.clone(), blast10.clone(), bypass.clone()], true);
    assert!(seeded.regressions.is_empty());
    assert_eq!(seeded.added, 3);
    assert_eq!(ratchet.entries["knot-1"].metric, Some(3));
    assert_eq!(ratchet.entries["blast-1"].metric, Some(10));
    assert_eq!(ratchet.entries["bypass-1"].metric, None);
    ratchet.save(&ratchet_path).unwrap();

    // 2. Reload and verify regression on metric growth + new finding.
    let mut loaded = ScanRatchet::load(&ratchet_path).unwrap();
    let knot4 = make_finding(
        "knot-1",
        "dependency-knots",
        "4 files form a cyclic dependency knot",
        vec![],
    );
    let reg = loaded.evaluate_and_ratchet(&[knot4, blast10.clone(), bypass.clone(), cc18], false);
    assert_eq!(reg.regressions.len(), 2);
    assert!(reg.regressions.iter().any(|f| f.id == "knot-1"
        && f.evidence
            .iter()
            .any(|e| e.kind == "scan-ratchet-regression")));
    assert!(reg.regressions.iter().any(|f| f.id == "cc-1"));
    // Ceiling must never be raised on regression.
    assert_eq!(loaded.entries["knot-1"].metric, Some(3));

    // 3. Improvement: knot shrinks 3 -> 2 and `bypass-1` is fixed -> auto-tighten & prune.
    let knot2 = make_finding(
        "knot-1",
        "dependency-knots",
        "2 files form a cyclic dependency knot",
        vec![],
    );
    let tightened = loaded.evaluate_and_ratchet(&[knot2, blast10], false);
    assert!(tightened.regressions.is_empty());
    assert_eq!(tightened.tightened, 1);
    assert_eq!(tightened.removed, 1);
    assert_eq!(loaded.entries["knot-1"].metric, Some(2));
    assert!(!loaded.entries.contains_key("bypass-1"));

    let _ = fs::remove_dir_all(&dir);
}
