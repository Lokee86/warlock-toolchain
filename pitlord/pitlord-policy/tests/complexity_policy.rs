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
    // 1 + if + && + || + for + if + 2 additional paths from 3 match arms = 8
    assert_eq!(compute_cyclomatic_complexity(sample_rust_file(), "rs"), 8);
    // Python: 1 + if + and + elif + for + except = 6
    let py = "def f(x):\n    # if and or\n    if x and True:\n        return 1\n    elif x:\n        for i in x:\n            pass\n    try:\n        pass\n    except Exception:\n        pass\n";
    assert_eq!(compute_cyclomatic_complexity(py, "py"), 6);
}

#[test]
fn policy_enforces_thresholds_ignores_files_and_functions_and_ratchets() {
    let root = temp_repo("policy-ratchet");
    fs::write(root.join("src/lib.rs"), sample_rust_file()).unwrap();
    let graph = sample_graph();

    // 1. Fails when `tangled` (CC=8) exceeds max_complexity=5.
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

    // 4. Ratchet: seed legacy function at CC=8 -> passes while <= 8.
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
    assert_eq!(ratchet.entries.get("src/lib.rs#tangled"), Some(&8));
    ratchet.entries.insert("other/mod.rs#outside".into(), 27);
    ratchet
        .save(&root.join(&doc.rules[0].ratchet_file))
        .unwrap();

    assert!(evaluate(&doc, &graph, &root).is_empty());

    // 5. Regression: bumping `tangled` above ratcheted ceiling 8 fails!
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

    // 6. Improvement: reducing `tangled` from 8 -> 6 auto-tightens ratchet ceiling to 6!
    let better = sample_rust_file().replace(
        "0 => return 1,\n                    1 => return 2,\n",
        "\n\n",
    );
    fs::write(root.join("src/lib.rs"), better).unwrap();
    assert!(evaluate(&doc, &graph, &root).is_empty());
    let reloaded = ComplexityRatchet::load(&root.join(&doc.rules[0].ratchet_file)).unwrap();
    assert_eq!(reloaded.entries.get("src/lib.rs#tangled"), Some(&6));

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
    assert_eq!(doc.entries["src/lib.rs#tangled"], 8);
    fs::remove_dir_all(root).unwrap();
}

fn function(path: &str, name: &str, start_line: u32, column: u32, end_line: u32) -> Node {
    Node {
        name: name.into(),
        path: path.into(),
        identity: format!("example::{name}"),
        kind: "function".into(),
        span: Some(Span {
            path: path.into(),
            start_line,
            start_column: column,
            end_line,
            ..Span::default()
        }),
        ..Node::default()
    }
}

#[test]
fn nested_function_is_measured_once_with_or_without_a_graph_entry() {
    let root = temp_repo("nested");
    let path = "src/lib.rs";
    fs::write(root.join(path), "/// Parent\nfn outer(a: bool) {\n    fn inner(a: bool) {\n        if a && ready() { work(); }\n    }\n    if a {inner(a)}\n}").unwrap();
    let mut graph = Graph {
        sources: vec![function(path, "outer", 1, 1, 7)],
        ..Graph::default()
    };
    let scores = |graph: &Graph| measure_graph_complexity(graph, &root, "");
    let without = scores(&graph);
    assert_eq!(without.len(), 2);
    assert_eq!(without[0].complexity, 2);
    assert_eq!(without[1].complexity, 3);
    assert!(
        without[1]
            .qualified_name
            .starts_with("example::outer::inner@")
    );
    assert_eq!((without[1].start_line, without[1].end_line), (3, 5));

    graph.sources.push(function(path, "inner", 3, 5, 5));
    let with = scores(&graph);
    assert_eq!(with.len(), 2);
    assert_eq!(with[1].qualified_name, "example::inner");
    assert_eq!(with[1].complexity, 3);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn same_line_functions_use_columns_and_do_not_share_decisions() {
    let root = temp_repo("columns");
    let path = "src/lib.rs";
    let source = "fn a() {} fn b(x: bool) { if x && ready() { work(); } }";
    fs::write(root.join(path), source).unwrap();
    let graph = Graph {
        sources: vec![function(path, "a", 1, 1, 1), function(path, "b", 1, 11, 1)],
        ..Graph::default()
    };
    let scores = measure_graph_complexity(&graph, &root, "");
    assert_eq!(
        scores.iter().map(|m| m.complexity).collect::<Vec<_>>(),
        [1, 3]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn python_soft_keyword_rename_does_not_trip_the_complexity_limit() {
    let root = temp_repo("soft-keyword");
    let path = "src/example.py";
    let graph = Graph {
        sources: vec![function(path, "check", 1, 1, 17)],
        ..Graph::default()
    };
    let mut doc = Document {
        version: 1,
        includes: vec![],
        areas: vec![],
        rules: vec![Rule {
            id: "cc".into(),
            rule_type: RULE_MAX_CYCLOMATIC_COMPLEXITY.into(),
            max_complexity: 15,
            ..Rule::default()
        }],
    };
    doc.normalize_and_validate().unwrap();
    let source = format!(
        "def check(item):\n    sort(items, key=lambda x: x.key)\n{}    return item\n",
        "    if item: work()\n".repeat(14)
    );
    for name in ["item", "case"] {
        fs::write(root.join(path), source.replace("item", name)).unwrap();
        assert_eq!(
            measure_graph_complexity(&graph, &root, "")[0].complexity,
            15
        );
        assert!(evaluate(&doc, &graph, &root).is_empty());
    }
    fs::write(
        root.join(path),
        source.replace("return item", "if item: return item"),
    )
    .unwrap();
    let findings = evaluate(&doc, &graph, &root);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].severity, "error");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn same_line_unicode_prefix_matches_the_correct_lambda() {
    let root = temp_repo("unicode");
    for (path, prefix, first, second) in [
        (
            "src/case.py",
            "é".repeat(40),
            "lambda: 0",
            "lambda x: 1 if x else 0",
        ),
        ("src/case.ts", "🦀".repeat(40), "() => 0", "x => x ? 1 : 0"),
    ] {
        let start = format!("\"{prefix}\"; a = ");
        let middle = format!("{start}{first}; b = ");
        let col = |text: &str| {
            if path.ends_with(".py") {
                text.chars().count() as u32 + 1
            } else {
                text.encode_utf16().count() as u32 + 1
            }
        };
        fs::write(root.join(path), format!("{middle}{second}")).unwrap();
        let graph = Graph {
            sources: vec![
                function(path, "a", 1, col(&start), 1),
                function(path, "b", 1, col(&middle), 1),
            ],
            ..Graph::default()
        };
        let scores = measure_graph_complexity(&graph, &root, "");
        assert_eq!(
            scores.iter().map(|m| m.complexity).collect::<Vec<_>>(),
            [1, 2],
            "{path}"
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unindexed_siblings_cannot_inherit_each_others_ceilings() {
    let root = temp_repo("siblings");
    let path = "src/example.rb";
    let graph = Graph {
        sources: vec![function(path, "visit", 1, 1, 4)],
        ..Graph::default()
    };
    let score = |a: &str, b: &str| {
        fs::write(root.join(path), format!("def visit(xs)\n{a}\n{b}\nend")).unwrap();
        measure_graph_complexity(&graph, &root, "")
    };
    let first = "xs.each { |x| work if x && x.ok? }";
    let next = "xs.each do |x| work if x end";
    let before = score(first, next);
    assert_eq!(
        before.iter().map(|m| m.complexity).collect::<Vec<_>>(),
        [1, 3, 2]
    );
    let reordered = score(next, first);
    assert_eq!(before[1].key(), reordered[2].key());
    assert_eq!(before[2].qualified_name, reordered[1].qualified_name);

    let after = score("xs.each do |x| work if x && x.ready? end", "");
    assert_eq!(after.len(), 2);
    assert!(
        before
            .iter()
            .all(|m| m.qualified_name != after[1].qualified_name)
    );
    let mut ratchet = ComplexityRatchet {
        version: 1,
        entries: BTreeMap::new(),
    };
    ratchet.ratchet(&before, 2, true);
    assert!(!ratchet.entries.contains_key(&after[1].key()));
    fs::remove_dir_all(root).unwrap();
}
