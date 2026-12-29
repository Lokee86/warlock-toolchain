use super::fixtures::*;
use super::*;
#[test]
fn strict_policy_rejects_dangling_edges_before_publication_and_reuse() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("v2");
    let repository = sha_id("dangling-repository");
    let source = sha_id("dangling-source");
    let valid_target = sha_id("dangling-valid-target");
    let missing_target = sha_id("dangling-missing-target");
    let shared = write_object(
        &state,
        None,
        None,
        vec![
            node(&repository, "repository", ".lexicon-repository", "repo"),
            node(&valid_target, "function", "lib/base.rb", "base"),
        ],
    );

    let file_content = sha_id("dangling-file-content");
    let file_object = write_object(
        &state,
        Some("src/a.go"),
        Some(&file_content),
        vec![
            node(&source, "type", "src/a.go", "User"),
            edge(&source, &valid_target),
            serde_json::json!({
                "record": "edge",
                "relation": "extends",
                "source": source,
                "target": missing_target,
                "span": {
                    "path": "src/a.go",
                    "start_line": 4,
                    "start_column": 1,
                    "end_line": 4,
                    "end_column": 25
                }
            }),
        ],
    );
    let snapshot_id = write_snapshot(
        &state,
        "dangling-commit",
        &shared,
        &file_content,
        &file_object,
    );
    let strict = || publish(&state, &snapshot_id, false, true, || Ok(())).unwrap_err();
    assert!(strict().to_string().contains("--fail-on-warnings"));
    assert!(current(&state).unwrap().is_none());
    let published = publish(&state, &snapshot_id, false, false, || Ok(())).unwrap();
    assert!(strict().to_string().contains("--fail-on-warnings"));
    let selected = pin(&state, None).unwrap();
    assert_eq!(selected.generation, published.pin.generation);
    assert_eq!(selected.warnings.len(), 1);
    let warnings = &selected.warnings[0];
    let output = &selected.graph;
    assert!(
        warnings.contains("src/a.go:4") && warnings.contains("relation=extends"),
        "warning must name file and relation: {warnings}"
    );

    // Valid edges were still compiled into the graph; only the dangling edge was skipped.
    let snapshot =
        crate::repository::RepositoryQuerySnapshot::open(output.join("repository.manifest"))
            .unwrap();
    let user_ids = snapshot.node_ids_by_name("User").unwrap();
    assert_eq!(user_ids.len(), 1);
    assert_eq!(snapshot.graph().edge_count(), 1);
}

#[test]
fn unknown_labels_preserve_evidence_and_warn_even_on_a_later_change() {
    use crate::repository::{NodeKind, RepositorySnapshot, UnresolvedReason};
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path();
    let source = sha_id("future");
    let target = sha_id("target");
    let shared = write_object(
        state,
        None,
        None,
        vec![
            node(&source, "future-node-kind", "shared", "future"),
            node(&target, "function", "shared", "known"),
            json!({"record":"edge","relation":"future-edge-relation","source":source,"target":target}),
            json!({"record":"unresolved","source":source,"relation":"calls","reason":"future-unresolved-reason","expression":"future()"}),
            json!({"record":"unresolved","source":source,"relation":"future-unresolved-relation","reason":"missing-target","expression":"ignored()"}),
        ],
    );
    let prepare = |label: &str| {
        let content = sha_id(label);
        let object = write_object(
            state,
            Some("src/a.go"),
            Some(&content),
            vec![node(&sha_id("function"), "function", "src/a.go", label)],
        );
        write_snapshot(state, label, &shared, &content, &object)
    };
    let published = publish(state, &prepare("first"), false, false, || Ok(())).unwrap();
    let snapshot =
        RepositorySnapshot::open(published.pin.graph.join("repository.manifest")).unwrap();
    let facts = snapshot.facts();
    assert!(facts.nodes.iter().any(|node| node.kind == NodeKind::Symbol));
    let store = crate::Store::new(state);
    let filter = crate::lookup::FindFilter {
        kind: Some("future-node-kind".into()),
        ..Default::default()
    };
    let found = store
        .find_filtered("CURRENT", "future-node-kind", &filter, 1)
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].node.id, source);
    assert_eq!(found[0].node.kind, "future-node-kind");
    assert!(facts.edges.is_empty());
    assert_eq!(facts.unresolved.len(), 1);
    assert_eq!(
        facts.unresolved[0].reason,
        UnresolvedReason::Unknown("future-unresolved-reason".to_owned())
    );
    for label in [
        "future-node-kind",
        "future-edge-relation",
        "future-unresolved-reason",
        "future-unresolved-relation",
    ] {
        assert!(published.pin.warnings.iter().any(|w| w.contains(label)));
    }
    let next = prepare("second");
    for _ in 0..2 {
        assert!(publish(state, &next, false, true, || Ok(())).is_err());
        assert_eq!(
            pin(state, None).unwrap().generation,
            published.pin.generation
        );
    }
    let accepted = publish(state, &next, false, false, || Ok(())).unwrap();
    assert_eq!(
        accepted.fallback.as_deref(),
        Some("previous-compatibility-warnings")
    );
    assert_eq!(accepted.pin.warnings, published.pin.warnings);
}

#[test]
fn standalone_commands_cannot_write_inside_a_managed_generation() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("external/v2");
    let shared = write_object(
        &state,
        None,
        None,
        vec![node(
            &sha_id("repo"),
            "repository",
            ".lexicon-repository",
            "repo",
        )],
    );
    let id = write_multi_file_snapshot(&state, "empty", &shared, &[]);
    let published = publish(&state, &id, false, false, || Ok(())).unwrap();
    let validate = crate::cli_commands::validate_artifact_output;
    assert!(validate(&published.pin.graph.join("unexpected")).is_err());
    assert!(validate(&state.join("extra")).is_err());
    assert!(validate(&temp.path().join(".warlock/arcana/v2/extra")).is_err());
    assert!(validate(&temp.path().join("standalone")).is_ok());
    assert_eq!(
        pin(&state, None).unwrap().generation,
        published.pin.generation
    );
}
