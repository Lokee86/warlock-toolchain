use std::fs;

use crate::{AdapterRequest, FactRecord, LanguageAdapter};

use super::{
    GoAdapter,
    tests::{TempDirectory, synthetic_helper},
};

fn repository(root: &TempDirectory) {
    fs::write(
        root.path.join("go.mod"),
        "module example.com/semantic\n\ngo 1.22\n",
    )
    .unwrap();
    fs::write(
        root.path.join("main.go"),
        "package semantic\n\nfunc run() error { return nil }\n",
    )
    .unwrap();
}

fn analyze(root: &TempDirectory, response: &str) -> crate::Analysis {
    GoAdapter::with_frontend(synthetic_helper(&root.path, response))
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap()
}

fn has_node(analysis: &crate::Analysis, kind: &str, name: &str, qualified: &str) -> bool {
    analysis.records.iter().any(|record| {
        matches!(record, FactRecord::Node(node)
            if node.kind == kind
                && node.name == name
                && node.qualified_name == qualified)
    })
}

const HANDLER: &str = r#"{"key":"3:2","span":{"start_line":3,"start_column":2,"end_line":3,"end_column":14},"actions":[{"kind":"propagate","span":{"start_line":4,"start_column":3,"end_line":4,"end_column":13}}],"flows":[{"kind":"continuation","span":{"start_line":3,"start_column":2,"end_line":3,"end_column":14}}]}"#;

#[test]
fn semantic_file_emits_capability_handler_and_outcome_nodes() {
    let root = TempDirectory::new("semantic-protocol");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","generated":false,"handlers":[HANDLER_JSON],"outcomes":[{"key":"6:3","obligation":"fallible","span":{"start_line":6,"start_column":3,"end_line":6,"end_column":10},"consume_span":{"start_line":6,"start_column":8,"end_line":6,"end_column":10}},{"key":"7:3","obligation":"async","span":{"start_line":7,"start_column":3,"end_line":7,"end_column":10}}]}]}"#
        .replace("HANDLER_JSON", HANDLER);
    let analysis = analyze(&root, &response);
    analysis.validate().unwrap();

    assert!(has_node(
        &analysis,
        "protocol",
        "semantic-capabilities:go:control-flow,error-handling,calls,source-spans,outcome-obligations",
        "@semantic/capabilities/go/main.go",
    ));
    assert!(has_node(
        &analysis,
        "protocol",
        "error-handler:go",
        "@semantic/error-handler/go/main.go:3:2",
    ));
    assert!(has_node(
        &analysis,
        "protocol",
        "error-action:propagate",
        "@semantic/error-handler/go/main.go:3:2/propagate:4:3",
    ));
    assert!(has_node(
        &analysis,
        "protocol",
        "error-flow:continuation",
        "@semantic/error-handler/go/main.go:3:2/flow-continuation:3:2",
    ));
    assert!(has_node(
        &analysis,
        "protocol",
        "outcome-operation:go:fallible",
        "@semantic/outcome-operation/go/main.go:6:3",
    ));
    assert!(has_node(
        &analysis,
        "protocol",
        "outcome-action:consume",
        "@semantic/outcome-operation/go/main.go:6:3/consume:6:8",
    ));
    assert!(has_node(
        &analysis,
        "protocol",
        "outcome-operation:go:async",
        "@semantic/outcome-operation/go/main.go:7:3",
    ));
    // The async outcome is unobserved: no consume action node.
    assert!(!analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Node(node)
            if node.name == "outcome-action:consume"
                && node.qualified_name.contains("main.go:7:3")
    )));
}

#[test]
fn contains_edges_carry_file_owner() {
    let root = TempDirectory::new("semantic-edges");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","handlers":[HANDLER_JSON]}]}"#
        .replace("HANDLER_JSON", HANDLER);
    let analysis = analyze(&root, &response);
    analysis.validate().unwrap();

    let node_ids: Vec<_> = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) => Some(node),
            _ => None,
        })
        .collect();
    let protocol_ids: std::collections::HashSet<_> = node_ids
        .iter()
        .filter(|node| node.kind == "protocol")
        .map(|node| node.id.clone())
        .collect();
    let edges: Vec<_> = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Edge(edge)
                if edge.relation == "contains" && protocol_ids.contains(&edge.source) =>
            {
                Some(edge)
            }
            _ => None,
        })
        .collect();
    assert!(!edges.is_empty());
    assert!(
        edges
            .iter()
            .all(|edge| edge.owner.as_deref() == Some("main.go"))
    );
    let by_qn = |qn: &str| node_ids.iter().find(|n| n.qualified_name == qn).unwrap();
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "contains"
                && edge.source == by_qn("@semantic/error-handler/go/main.go:3:2").id
                && edge.target
                    == by_qn("@semantic/error-handler/go/main.go:3:2/propagate:4:3").id
    )));
}

#[test]
fn generated_file_suppresses_all_semantic_protocol_nodes() {
    let root = TempDirectory::new("semantic-generated");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","generated":true,"handlers":[HANDLER_JSON],"outcomes":[{"key":"6:3","obligation":"fallible","span":{"start_line":6,"start_column":3,"end_line":6,"end_column":10}}]}]}"#
        .replace("HANDLER_JSON", HANDLER);
    let analysis = analyze(&root, &response);
    analysis.validate().unwrap();
    assert!(!analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Node(node) if node.kind == "protocol"
    )));
}

#[test]
fn unknown_action_kind_fails_closed() {
    let root = TempDirectory::new("semantic-bad-action");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","handlers":[{"key":"3:2","span":{"start_line":3,"start_column":2,"end_line":3,"end_column":14},"actions":[{"kind":"swallow","span":{"start_line":4,"start_column":3,"end_line":4,"end_column":13}}]}]}]}"#;
    let error = GoAdapter::with_frontend(synthetic_helper(&root.path, response))
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("action kind"), "{error}");
}

#[test]
fn unknown_flow_kind_fails_closed() {
    let root = TempDirectory::new("semantic-bad-flow");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","handlers":[{"key":"3:2","span":{"start_line":3,"start_column":2,"end_line":3,"end_column":14},"flows":[{"kind":"mystery","span":{"start_line":3,"start_column":2,"end_line":3,"end_column":14}}]}]}]}"#;
    let error = GoAdapter::with_frontend(synthetic_helper(&root.path, response))
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("flow kind"), "{error}");
}

#[test]
fn unknown_obligation_fails_closed() {
    let root = TempDirectory::new("semantic-bad-obligation");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","outcomes":[{"key":"6:3","obligation":"mystery","span":{"start_line":6,"start_column":3,"end_line":6,"end_column":10}}]}]}"#;
    let error = GoAdapter::with_frontend(synthetic_helper(&root.path, response))
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("obligation"), "{error}");
}

#[test]
fn owner_outside_inventory_fails_closed() {
    let root = TempDirectory::new("semantic-bad-owner");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"ghost.go"}]}"#;
    let error = GoAdapter::with_frontend(synthetic_helper(&root.path, response))
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("not in the inventory"), "{error}");
}

#[test]
fn semantic_file_nodes_scope_to_owner() {
    let root = TempDirectory::new("semantic-scope");
    repository(&root);
    fs::create_dir_all(root.path.join("sub")).unwrap();
    fs::write(
        root.path.join("sub").join("sub.go"),
        "package sub\n\nfunc Other() error { return nil }\n",
    )
    .unwrap();
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","handlers":[HANDLER_JSON]},{"observation":"semantic-file","owner":"sub/sub.go","outcomes":[{"key":"4:2","obligation":"fallible","span":{"start_line":4,"start_column":2,"end_line":4,"end_column":9}}]}]}"#
        .replace("HANDLER_JSON", HANDLER);
    let analysis = analyze(&root, &response);
    analysis.validate().unwrap();

    for record in &analysis.records {
        let FactRecord::Node(node) = record else {
            continue;
        };
        if node.kind != "protocol" {
            continue;
        }
        if node.qualified_name.contains("/main.go") {
            assert_eq!(node.owner.as_deref(), Some("main.go"), "{node:?}");
        }
        if node.qualified_name.contains("/sub/sub.go") {
            assert_eq!(node.owner.as_deref(), Some("sub/sub.go"), "{node:?}");
        }
    }
    assert!(has_node(
        &analysis,
        "protocol",
        "outcome-operation:go:fallible",
        "@semantic/outcome-operation/go/sub/sub.go:4:2",
    ));
}

#[test]
fn semantic_file_materialization_is_deterministic() {
    let root = TempDirectory::new("semantic-determinism");
    repository(&root);
    let response = r#"{"protocol_version":3,"observations":[{"observation":"semantic-file","owner":"main.go","handlers":[HANDLER_JSON],"outcomes":[{"key":"6:3","obligation":"fallible","span":{"start_line":6,"start_column":3,"end_line":6,"end_column":10}}]}]}"#
        .replace("HANDLER_JSON", HANDLER);
    let first = analyze(&root, &response);
    let second = analyze(&root, &response);
    assert_eq!(first.records, second.records);
}
