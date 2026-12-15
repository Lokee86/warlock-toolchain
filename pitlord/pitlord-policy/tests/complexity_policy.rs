use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use pitlord_core::{
    ComplexityRatchet, Graph, Node, Span, compute_cyclomatic_complexity, measure_graph_complexity,
};
use pitlord_policy::{Document, RULE_MAX_CYCLOMATIC_COMPLEXITY, Rule, evaluate};

fn temp_repo(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pitlord-cc-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    dir
}

fn sample_rust_file() -> &'static str {
    r##"// if while for && || in comments must not count
pub fn simple(x: i32) -> i32 {
    let s = "if while && || => in strings must not count";
    let r = r#"for if && ||"#;
    let _ = (s, r);
    x + 1
}

pub fn tangled(a: i32, b: i32, c: bool) -> i32 {
    if a > 0 && b > 0 || c {
        for i in 0..a {
            if i % 2 == 0 {
                match i {
                    0 => return 1,
                    1 => return 2,
                    _ => {}
                }
            }
        }
    }
    0
}
"##
}

fn sample_graph() -> Graph {
    Graph {
        sources: vec![
            Node {
                node_id: 1,
                key: "src/lib.rs#simple".into(),
                identity: "crate::simple".into(),
                kind: "function".into(),
                path: "src/lib.rs".into(),
                name: "simple".into(),
                span: Some(Span {
                    path: "src/lib.rs".into(),
                    start_line: 2,
                    start_column: 1,
                    end_line: 7,
                    end_column: 1,
                }),
            },
            Node {
                node_id: 2,
                key: "src/lib.rs#tangled".into(),
                identity: "crate::tangled".into(),
                kind: "function".into(),
                path: "src/lib.rs".into(),
                name: "tangled".into(),
                span: Some(Span {
                    path: "src/lib.rs".into(),
                    start_line: 9,
                    start_column: 1,
                    end_line: 22,
                    end_column: 1,
                }),
            },
        ],
        ..Graph::default()
    }
}

#[test]
fn computes_cc_ignoring_comments_and_strings_across_languages() {
    assert_eq!(
        compute_cyclomatic_complexity("fn f() { let s = \"if && ||\"; /* while */ }", "rs"),
        1
    );
    // 1 + if + && + || + for + if + 3 match arms (`=>`) = 9
    assert_eq!(compute_cyclomatic_complexity(sample_rust_file(), "rs"), 9);
    // Python: 1 + if + and + elif + for + except = 6
    let py = "def f(x):\n    # if and or\n    if x and True:\n        return 1\n    elif x:\n        for i in x:\n            pass\n    try:\n        pass\n    except Exception:\n        pass\n";
    assert_eq!(compute_cyclomatic_complexity(py, "py"), 6);
}

#[test]
fn policy_enforces_thresholds_ignores_files_and_functions_and_ratchets() {
    let root = temp_repo("policy-ratchet");
    fs::write(root.join("src/lib.rs"), sample_rust_file()).unwrap();
    let graph = sample_graph();

    // 1. Fails when `tangled` (CC=9) exceeds max_complexity=5.
    let mut doc = Document {
        version: 1,
        includes: Vec::new(),
        areas: Vec::new(),
        rules: vec![Rule {
            id: "cc-limit".into(),
            rule_type: RULE_MAX_CYCLOMATIC_COMPLEXITY.into(),
            max_complexity: 5,
            warn_complexity: 3,
            ..Rule::default()
        }],
    };
    doc.normalize_and_validate().unwrap();
    let diags = evaluate(&doc, &graph, &root);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].severity, "error");
    assert!(diags[0].evidence[0].issue.contains("complexity-exceeded"));

    // 2. Ignoring the function suppresses the violation.
    doc.rules[0].ignore_functions = vec!["tangled".into()];
    doc.normalize_and_validate().unwrap();
    assert!(evaluate(&doc, &graph, &root).is_empty());

    // 3. Ignoring the file suppresses the violation.
    doc.rules[0].ignore_functions.clear();
    doc.rules[0].exclude_paths = vec!["src/lib.rs".into()];
    doc.normalize_and_validate().unwrap();
    assert!(evaluate(&doc, &graph, &root).is_empty());

    // 4. Ratchet: seed legacy function at CC=9 -> passes while <= 9.
    doc.rules[0].exclude_paths.clear();
    doc.rules[0].ratchet_file = "tools/pitlord/cc-ratchet.json".into();
    doc.rules[0].ratchet_tighten = true;
    doc.normalize_and_validate().unwrap();

    let measurements = measure_graph_complexity(&graph, &root, "");
    let mut ratchet = ComplexityRatchet {
        version: 1,
        entries: BTreeMap::new(),
    };
    let seeded = ratchet.ratchet(&measurements, 5, true);
    assert_eq!(seeded.added, 1);
    assert_eq!(ratchet.entries.get("src/lib.rs#tangled"), Some(&9));
    ratchet.entries.insert("other/mod.rs#outside".into(), 27);
    ratchet
        .save(&root.join(&doc.rules[0].ratchet_file))
        .unwrap();

    assert!(evaluate(&doc, &graph, &root).is_empty());

    // 5. Regression: bumping `tangled` above ratcheted ceiling 9 fails!
    let worse =
        sample_rust_file().replace("return 2,", "return 2,\n                    2 => return 3,");
    fs::write(root.join("src/lib.rs"), worse).unwrap();
    let regressed = evaluate(&doc, &graph, &root);
    assert_eq!(regressed.len(), 1);
    assert!(
        regressed[0].evidence[0]
            .issue
            .contains("complexity-ratchet-regression")
    );

    // Truncated sources cannot supply a score for a stale span.
    fs::write(
        root.join("src/lib.rs"),
        sample_rust_file()
            .lines()
            .take(11)
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let path = root.join(&doc.rules[0].ratchet_file);
    let before = fs::read(&path).unwrap();
    assert!(evaluate(&doc, &graph, &root)[0].message.contains("stale"));
    assert_eq!(fs::read(&path).unwrap(), before);

    // 6. Improvement: reducing `tangled` from 9 -> 7 auto-tightens ratchet ceiling to 7!
    let better = sample_rust_file().replace(
        "0 => return 1,\n                    1 => return 2,\n",
        "\n\n",
    );
    fs::write(root.join("src/lib.rs"), better).unwrap();
    assert!(evaluate(&doc, &graph, &root).is_empty());
    let reloaded = ComplexityRatchet::load(&root.join(&doc.rules[0].ratchet_file)).unwrap();
    assert_eq!(reloaded.entries.get("src/lib.rs#tangled"), Some(&7));

    assert_eq!(reloaded.entries.get("other/mod.rs#outside"), Some(&27));
    fs::write(&path, "{bad").unwrap();
    assert!(evaluate(&doc, &graph, &root)[0].message.contains("ratchet"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{bad");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn policy_loads_complete_source_scope_and_requires_live_files() {
    use pitlord_policy::{requires_repository, source_prefixes};
    let root = temp_repo("scope");
    let mut doc = Document {
        version: 1,
        includes: vec![],
        areas: vec![],
        rules: vec![Rule {
            id: "cc".into(),
            rule_type: RULE_MAX_CYCLOMATIC_COMPLEXITY.into(),
            max_complexity: 5,
            ..Rule::default()
        }],
    };
    doc.normalize_and_validate().unwrap();
    assert_eq!(source_prefixes(&doc), ["."]);
    assert!(requires_repository(&doc));
    let graph = sample_graph();
    assert_eq!(evaluate(&doc, &graph, &root)[0].severity, "error");
    fs::write(root.join("src/lib.rs"), sample_rust_file()).unwrap();
    for scope in [".", "src/*.rs", "*.rs"] {
        doc.rules[0].include_paths = vec![scope.into()];
        doc.normalize_and_validate().unwrap();
        assert!(source_prefixes(&doc).iter().all(|p| !p.contains('*')));
        assert_eq!(evaluate(&doc, &graph, &root).len(), 1, "{scope}");
    }
    doc.rules[0].ratchet_tighten = true;
    assert!(doc.normalize_and_validate().is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn logical_operators_skip_nullish_and_rust_closure_syntax() {
    assert_eq!(
        compute_cyclomatic_complexity("return a ?? b?.value;", "ts"),
        1
    );
    assert_eq!(
        compute_cyclomatic_complexity("fn f() { let f = || 1; if a || b {} }", "rs"),
        3
    );
    assert_eq!(
        compute_cyclomatic_complexity("/* /* nested */ if a && b */ if c {}", "rs"),
        2
    );
}

#[test]
fn policy_schema_includes_the_complexity_rule() {
    let schema: serde_json::Value =
        serde_json::from_slice(pitlord_policy::POLICY_SCHEMA_V1_BYTES).unwrap();
    let rule = &schema["$defs"]["maxCyclomaticComplexity"];
    assert_eq!(
        rule["properties"]["type"]["const"],
        RULE_MAX_CYCLOMATIC_COMPLEXITY
    );
    assert_eq!(rule["properties"]["max_complexity"]["minimum"], 1);
}

#[cfg(unix)]
#[test]
fn ratchet_cannot_follow_a_link_out_of_the_checkout() {
    let root = temp_repo("link");
    let outside = temp_repo("outside");
    fs::write(root.join("src/lib.rs"), sample_rust_file()).unwrap();
    let bytes = r#"{"version":1,"entries":{"src/lib.rs#tangled":20}}"#;
    fs::write(outside.join("limits.json"), bytes).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("tools")).unwrap();
    let doc = Document {
        version: 1,
        includes: vec![],
        areas: vec![],
        rules: vec![Rule {
            id: "cc".into(),
            rule_type: RULE_MAX_CYCLOMATIC_COMPLEXITY.into(),
            max_complexity: 5,
            ratchet_file: "tools/limits.json".into(),
            ratchet_tighten: true,
            ..Rule::default()
        }],
    };
    assert_eq!(evaluate(&doc, &sample_graph(), &root)[0].severity, "error");
    assert_eq!(
        fs::read_to_string(outside.join("limits.json")).unwrap(),
        bytes
    );
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn same_name_measurements_tighten_once_to_the_highest_score() {
    let root = temp_repo("duplicates");
    fs::write(root.join("src/lib.rs"), sample_rust_file()).unwrap();
    let mut measurements = measure_graph_complexity(&sample_graph(), &root, "");
    measurements[0].symbol = "tangled".into();
    let mut doc = ComplexityRatchet::default();
    doc.entries.insert("src/lib.rs#tangled".into(), 15);
    let update = doc.tighten_observed(&measurements, 5);
    assert_eq!(update.tightened, 1);
    assert_eq!(doc.entries["src/lib.rs#tangled"], 9);
    fs::remove_dir_all(root).unwrap();
}
