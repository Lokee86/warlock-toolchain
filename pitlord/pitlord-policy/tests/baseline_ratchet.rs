use pitlord_core::Node;
use pitlord_policy::baseline::{self, build, tighten};
use pitlord_policy::{Diagnostic, Evidence};

fn diag(rule_id: &str, path: &str) -> Diagnostic {
    Diagnostic {
        rule_id: rule_id.to_owned(),
        message: "violation".to_owned(),
        severity: "error".to_owned(),
        evidence: vec![Evidence {
            issue: "forbidden-dependency".to_owned(),
            source: Node {
                node_id: 1,
                key: format!("{path}#a"),
                identity: format!("{path}#a"),
                kind: "file".to_owned(),
                path: path.to_owned(),
                name: "a".to_owned(),
                span: None,
            },
            relation: "imports".to_owned(),
            target: None,
            areas: vec!["core".to_owned()],
            source_area: "core".to_owned(),
            target_area: "cli".to_owned(),
        }],
    }
}

#[test]
fn baseline_tighten_prunes_resolved_violations_and_keeps_active_ones() {
    let d1 = diag("no-cli", "src/a.rs");
    let d2 = diag("no-cli", "src/b.rs");
    let mut base = build(&[d1.clone(), d2]);
    assert_eq!(base.entries.len(), 2);

    // `src/b.rs` was fixed -> tighten removes its fingerprint so it cannot regress back.
    let pruned = tighten(&mut base, std::slice::from_ref(&d1));
    assert_eq!(pruned, 1);
    assert_eq!(base.entries.len(), 1);

    // Remaining `src/a.rs` is still suppressed, while re-introducing `src/b.rs` now fails.
    let (filtered, suppressed) = baseline::apply(&base, &[d1, diag("no-cli", "src/b.rs")]);
    assert_eq!(suppressed, 1);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].evidence[0].source.path, "src/b.rs");
}
