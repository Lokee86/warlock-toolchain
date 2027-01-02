use super::fixtures::*;
use super::{pin, publish};
use crate::repository::RepositorySnapshot;
use arcana_index::reader::SnapshotMetadata;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;

// Compare logical identities instead of generation-local dense node IDs.
fn normalize(value: &mut Value, keys: &BTreeMap<u64, String>) {
    match value {
        Value::Object(object) => {
            if object.contains_key("source_node_id") && object.contains_key("target_node_id") {
                object.remove("id"); // export's ID is derived from dense IDs
            }
            object.remove("current_snapshot");
            object.remove("other_snapshot");
            let own_key = object.get("key").and_then(Value::as_str).map(str::to_owned);
            for (name, field) in object {
                if name == "node_id" || name.ends_with("_node_id") {
                    if let Some(id) = field.as_u64() {
                        *field = Value::String(
                            own_key
                                .clone()
                                .filter(|_| name == "node_id")
                                .unwrap_or_else(|| keys[&id].clone()),
                        );
                    }
                } else {
                    normalize(field, keys);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                normalize(value, keys);
            }
        }
        _ => {}
    }
}

fn compare_clean(
    state: &std::path::Path,
    snapshot: &str,
    actual: &std::path::Path,
    previous: Option<&std::path::Path>,
) -> tempfile::TempDir {
    use crate::protocol::ProtocolSnapshot;
    use crate::repository::RepositoryQuerySnapshot;

    let clean = tempfile::tempdir().unwrap();
    let input = SnapshotMetadata::load(state, snapshot).unwrap();
    assert_eq!(
        crate::projection::build(&input, clean.path(), None)
            .unwrap()
            .mode,
        "rebuild"
    );
    let query = |path: &std::path::Path| {
        RepositoryQuerySnapshot::open(path.join("repository.manifest")).unwrap()
    };
    let actual_query = query(actual);
    let clean_query = query(clean.path());
    let keys = |snapshot: &RepositoryQuerySnapshot| -> BTreeMap<u64, String> {
        snapshot
            .entries()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    u64::from(entry.node_id.0),
                    format!("{:016x}", entry.fact.key.0),
                )
            })
            .collect()
    };
    let actual_keys = keys(&actual_query);
    let clean_keys = keys(&clean_query);
    let actual_protocol = ProtocolSnapshot::open(actual).unwrap();
    let clean_protocol = ProtocolSnapshot::open(clean.path()).unwrap();
    let run = |protocol: &ProtocolSnapshot, request: &Value, keys: &BTreeMap<u64, String>| {
        let mut response = protocol.handle_line(&request.to_string());
        assert_eq!(response["ok"], true, "{request}: {response}");
        let mut result = response["result"].take();
        normalize(&mut result, keys);
        if request["op"] == "export_graph" {
            for field in ["nodes", "edges"] {
                result[field]
                    .as_array_mut()
                    .unwrap()
                    .sort_by_key(Value::to_string);
            }
        }
        result
    };
    let compare = |request: Value| {
        assert_eq!(
            run(&actual_protocol, &request, &actual_keys),
            run(&clean_protocol, &request, &clean_keys),
            "{request}"
        );
    };
    compare(json!({"op":"export_graph", "limit":100}));
    compare(json!({"op":"unresolved", "limit":100}));
    if let Some(previous) = previous {
        compare(json!({"op":"diff", "other_snapshot":previous, "limit":100}));
    }
    // Query corresponding names separately because dense IDs are generation-local.
    let names: Vec<String> = clean_query
        .entries()
        .map(|entry| entry.unwrap().fact.name)
        .collect();
    for name in &names {
        let actual_id = actual_query.node_ids_by_name(name).unwrap()[0].0;
        let clean_id = clean_query.node_ids_by_name(name).unwrap()[0].0;
        for direction in ["incoming", "outgoing"] {
            let a =
                json!({"op":"neighbors", "node_id":actual_id, "direction":direction, "limit":100});
            let b =
                json!({"op":"neighbors", "node_id":clean_id, "direction":direction, "limit":100});
            assert_eq!(
                run(&actual_protocol, &a, &actual_keys),
                run(&clean_protocol, &b, &clean_keys),
                "{name} {direction}"
            );
        }
        let a = json!({"op":"impact", "node_id":actual_id, "max_depth":8, "limit":100});
        let b = json!({"op":"impact", "node_id":clean_id, "max_depth":8, "limit":100});
        assert_eq!(
            run(&actual_protocol, &a, &actual_keys),
            run(&clean_protocol, &b, &clean_keys),
            "impact {name}"
        );
        for target in &names {
            let actual_target = actual_query.node_ids_by_name(target).unwrap()[0].0;
            let clean_target = clean_query.node_ids_by_name(target).unwrap()[0].0;
            let a = json!({"op":"paths", "from_node_id":actual_id, "to_node_id":actual_target, "max_depth":8, "limit":100});
            let b = json!({"op":"paths", "from_node_id":clean_id, "to_node_id":clean_target, "max_depth":8, "limit":100});
            assert_eq!(
                run(&actual_protocol, &a, &actual_keys),
                run(&clean_protocol, &b, &clean_keys),
                "path {name} -> {target}"
            );
        }
    }
    clean
}

fn compare_compacted(
    state: &std::path::Path,
    snapshot: &str,
    actual: &std::path::Path,
    previous: &std::path::Path,
) {
    use crate::repository::{RepositoryQuerySnapshot, repository_artifact_file_checksum};
    use crate::snapshot::compact_snapshot;
    let output = tempfile::tempdir().unwrap();
    let manifest = output.path().join("graph.manifest");
    let source = RepositoryQuerySnapshot::open(actual.join("repository.manifest")).unwrap();
    let mut repository = source.manifest().clone();
    let compacted =
        compact_snapshot(actual.join("graph.manifest"), &manifest, "graph.arcana", 1).unwrap();
    assert!(compacted.overlay_file.is_none());
    assert_eq!(compacted.snapshot_id, repository.graph_snapshot_id);
    fs::copy(
        actual.join(&repository.repository_store_file),
        output.path().join(&repository.repository_store_file),
    )
    .unwrap();
    repository.graph_manifest_checksum = repository_artifact_file_checksum(&manifest).unwrap();
    fs::write(
        output.path().join("repository.manifest"),
        repository.encode().unwrap(),
    )
    .unwrap();
    let _clean = compare_clean(state, snapshot, output.path(), Some(previous));
}
fn neighbor_names(
    snapshot: &crate::repository::RepositoryQuerySnapshot,
    name: &str,
    reverse: bool,
) -> Vec<String> {
    let id = snapshot.node_ids_by_name(name).unwrap()[0];
    let neighbors = if reverse {
        snapshot.graph().reverse_neighbors(id).unwrap()
    } else {
        snapshot.graph().forward_neighbors(id).unwrap()
    };
    let mut names: Vec<String> = neighbors
        .into_iter()
        .map(|n| snapshot.entry(n.node).unwrap().unwrap().fact.name)
        .collect();
    names.sort();
    names
}

#[test]
fn successive_disjoint_overlays_revert_and_repeated_open_match_clean_control() {
    use crate::repository::RepositoryQuerySnapshot;

    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("v2");
    let shared = write_object(
        &state,
        None,
        None,
        vec![node(
            &sha_id("multi-repo"),
            "repository",
            ".lexicon-repository",
            "repo",
        )],
    );
    let (a1, a2, ac) = (
        sha_id("alpha_one"),
        sha_id("alpha_two"),
        sha_id("alpha_call"),
    );
    let (b1, b2, bc) = (sha_id("beta_one"), sha_id("beta_two"), sha_id("beta_call"));
    let make_obj = |file: &str, label: &str, nodes: Vec<serde_json::Value>| {
        let content = sha_id(label);
        let obj = write_object(&state, Some(file), Some(&content), nodes);
        (content, obj)
    };
    let alpha_a1 = make_obj(
        "alpha.go",
        "a1",
        vec![
            node(&a1, "function", "alpha.go", "alpha_one"),
            node(&a2, "function", "alpha.go", "alpha_two"),
            node(&ac, "function", "alpha.go", "alpha_call"),
            edge(&ac, &a1),
            edge(&a2, &bc),
            json!({"record":"unresolved", "source":&ac, "relation":"calls", "expression":"missing_one()", "reason":"dynamic-target"}),
        ],
    );
    let alpha_a2 = make_obj(
        "alpha.go",
        "a2",
        vec![
            node(&a1, "function", "alpha.go", "alpha_one"),
            node(&a2, "function", "alpha.go", "alpha_two"),
            node(&ac, "function", "alpha.go", "alpha_call"),
            edge(&ac, &a2),
            edge(&a2, &bc),
            json!({"record":"unresolved", "source":&ac, "relation":"calls", "expression":"missing_two()", "reason":"dynamic-target"}),
        ],
    );
    let beta_b1 = make_obj(
        "beta.go",
        "b1",
        vec![
            node(&b1, "function", "beta.go", "beta_one"),
            node(&b2, "function", "beta.go", "beta_two"),
            node(&bc, "function", "beta.go", "beta_call"),
            edge(&bc, &b1),
        ],
    );
    let beta_b2 = make_obj(
        "beta.go",
        "b2",
        vec![
            node(&b1, "function", "beta.go", "beta_one"),
            node(&b2, "function", "beta.go", "beta_two"),
            node(&bc, "function", "beta.go", "beta_call"),
            edge(&bc, &b2),
        ],
    );

    let prepare = |label: &str, a: &(String, String), b: &(String, String)| {
        write_multi_file_snapshot(
            &state,
            label,
            &shared,
            &[("alpha.go", &a.0, &a.1), ("beta.go", &b.0, &b.1)],
        )
    };
    let commit = |id: &str, mode: &str| {
        let result = publish(&state, id, false, false, || Ok(())).unwrap();
        assert_eq!(result.mode, mode, "{result:?}");
        let selected = pin(&state, None).unwrap();
        assert_eq!(selected.snapshot_id, id);
        assert_eq!(selected.generation, result.pin.generation);
        selected
    };
    let open = |graph: &std::path::Path| {
        RepositoryQuerySnapshot::open(graph.join("repository.manifest")).unwrap()
    };

    // Initial build
    let s0 = prepare("s0", &alpha_a1, &beta_b1);
    let p0 = commit(&s0, "rebuild");
    let c0 = compare_clean(&state, &s0, &p0.graph, None);
    let g0 = open(&p0.graph);
    assert_eq!(neighbor_names(&g0, "alpha_call", false), vec!["alpha_one"]);
    assert_eq!(neighbor_names(&g0, "beta_call", false), vec!["beta_one"]);
    assert!(neighbor_names(&g0, "alpha_two", true).is_empty());

    // First overlay: alpha.go -> alpha_two
    let s1 = prepare("s1", &alpha_a2, &beta_b1);
    let p1 = commit(&s1, "overlay");
    let c1 = compare_clean(&state, &s1, &p1.graph, Some(c0.path()));
    let g1 = open(&p1.graph);
    assert_eq!(neighbor_names(&g1, "alpha_call", false), vec!["alpha_two"]);
    assert_eq!(neighbor_names(&g1, "beta_call", false), vec!["beta_one"]);
    assert_eq!(neighbor_names(&g1, "alpha_two", true), vec!["alpha_call"]);

    // Second overlay: beta.go -> beta_two (disjoint from alpha.go)
    let s2 = prepare("s2", &alpha_a2, &beta_b2);
    let p2 = commit(&s2, "overlay");
    let c2 = compare_clean(&state, &s2, &p2.graph, Some(c1.path()));
    compare_compacted(&state, &s2, &p2.graph, c1.path());
    for graph in [open(&p2.graph), open(c2.path())] {
        assert_eq!(
            neighbor_names(&graph, "alpha_call", false),
            vec!["alpha_two"]
        );
        assert_eq!(neighbor_names(&graph, "beta_call", false), vec!["beta_two"]);
        assert_eq!(
            neighbor_names(&graph, "alpha_two", true),
            vec!["alpha_call"]
        );
        assert_eq!(neighbor_names(&graph, "beta_two", true), vec!["beta_call"]);
    }

    // Repeated open returns mode=existing and preserves composed answers
    assert_eq!(commit(&s2, "existing").generation, p2.generation);
    let g2_again = open(&p2.graph);
    assert_eq!(
        neighbor_names(&g2_again, "alpha_call", false),
        vec!["alpha_two"]
    );
    assert_eq!(
        neighbor_names(&g2_again, "beta_call", false),
        vec!["beta_two"]
    );
    assert_eq!(
        neighbor_names(&g2_again, "alpha_two", true),
        vec!["alpha_call"]
    );

    // Third overlay: revert alpha.go -> alpha_one while keeping beta.go -> beta_two
    let s3 = prepare("s3", &alpha_a1, &beta_b2);
    let p3 = commit(&s3, "overlay");
    let c3 = compare_clean(&state, &s3, &p3.graph, Some(c2.path()));
    let g3 = open(&p3.graph);
    assert_eq!(neighbor_names(&g3, "alpha_call", false), vec!["alpha_one"]);
    assert_eq!(neighbor_names(&g3, "beta_call", false), vec!["beta_two"]);
    assert!(neighbor_names(&g3, "alpha_two", true).is_empty());
    assert_eq!(neighbor_names(&g3, "beta_two", true), vec!["beta_call"]);

    // Fourth overlay: revert beta.go -> beta_one (composed overlay returns to empty)
    let s4 = prepare("s4", &alpha_a1, &beta_b1);
    let p4 = commit(&s4, "overlay");
    let c4 = compare_clean(&state, &s4, &p4.graph, Some(c3.path()));
    assert!(!p4.graph.join("overlay.arcana").exists());
    let g4 = open(&p4.graph);
    assert_eq!(neighbor_names(&g4, "alpha_call", false), vec!["alpha_one"]);
    assert_eq!(neighbor_names(&g4, "beta_call", false), vec!["beta_one"]);

    // Delete beta.go and remove the now-invalid cross-file edge in alpha.go.
    let alpha_without_beta = make_obj(
        "alpha.go",
        "a3",
        vec![
            node(&a1, "function", "alpha.go", "alpha_one"),
            node(&a2, "function", "alpha.go", "alpha_two"),
            node(&ac, "function", "alpha.go", "alpha_call"),
            edge(&ac, &a1),
            json!({"record":"unresolved", "source":&ac, "relation":"calls", "expression":"missing_one()", "reason":"dynamic-target"}),
        ],
    );
    let s5 = write_multi_file_snapshot(
        &state,
        "s5",
        &shared,
        &[("alpha.go", &alpha_without_beta.0, &alpha_without_beta.1)],
    );
    let p5 = commit(&s5, "rebuild");
    let _c5 = compare_clean(&state, &s5, &p5.graph, Some(c4.path()));
}

#[test]
fn managed_incremental_store_matches_clean_rebuild() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("v2");
    let repository = sha_id("diff-repository");
    let source = sha_id("diff-source");
    let first_target = sha_id("diff-first-target");
    let second_target = sha_id("diff-second-target");
    let third_target = sha_id("diff-third-target");
    let shared = write_object(
        &state,
        None,
        None,
        vec![
            node(&repository, "repository", ".lexicon-repository", "repo"),
            node(&first_target, "function", "shared", "first"),
            node(&second_target, "function", "shared", "second"),
            node(&third_target, "function", "shared", "third"),
        ],
    );

    let first_content = sha_id("diff-content-one");
    let first_file = write_object(
        &state,
        Some("src/a.go"),
        Some(&first_content),
        vec![
            node(&source, "function", "src/a.go", "source-old"),
            edge(&source, &first_target),
            edge(&source, &second_target),
            json!({
                "record": "unresolved",
                "source": source,
                "relation": "calls",
                "expression": "old-one()",
                "reason": "dynamic-target"
            }),
            json!({
                "record": "unresolved",
                "source": source,
                "relation": "calls",
                "expression": "old-two()",
                "reason": "dynamic-target"
            }),
        ],
    );
    let first_id = write_snapshot(&state, "diff-first", &shared, &first_content, &first_file);
    publish(&state, &first_id, false, false, || Ok(())).unwrap();
    let second_content = sha_id("diff-content-two");
    let second_file = write_object(
        &state,
        Some("src/a.go"),
        Some(&second_content),
        vec![
            node(&source, "function", "src/a.go", "source-new"),
            edge(&source, &second_target),
            edge(&source, &second_target),
            edge(&source, &third_target),
            json!({
                "record": "unresolved",
                "source": source,
                "relation": "calls",
                "expression": "new-target()",
                "reason": "dynamic-target"
            }),
        ],
    );
    let second_id = write_snapshot(
        &state,
        "diff-second",
        &shared,
        &second_content,
        &second_file,
    );
    let projected = publish(&state, &second_id, false, false, || Ok(())).unwrap();
    assert_eq!(projected.mode, "overlay");
    let rebuilt = publish(&state, &second_id, true, false, || Ok(())).unwrap();
    assert_eq!(rebuilt.mode, "rebuild");
    assert_ne!(rebuilt.pin.generation, projected.pin.generation);
    let incremental_output = &projected.pin.graph;
    let clean_output = &rebuilt.pin.graph;
    assert_eq!(
        fs::read(incremental_output.join("repository.arcana")).unwrap(),
        fs::read(clean_output.join("repository.arcana")).unwrap()
    );

    let incremental =
        RepositorySnapshot::open(incremental_output.join("repository.manifest")).unwrap();
    let clean = RepositorySnapshot::open(clean_output.join("repository.manifest")).unwrap();
    assert_eq!(incremental.facts(), clean.facts());
    assert_eq!(
        incremental.manifest().repository_id,
        clean.manifest().repository_id
    );
    assert_eq!(
        incremental.manifest().repository_store_checksum,
        clean.manifest().repository_store_checksum
    );
    assert_eq!(
        incremental.manifest().node_count,
        clean.manifest().node_count
    );
    assert_eq!(
        incremental.manifest().edge_count,
        clean.manifest().edge_count
    );
    assert_eq!(
        incremental.manifest().unresolved_count,
        clean.manifest().unresolved_count
    );
    assert_eq!(incremental.facts().edges.len(), 2);
    assert_eq!(incremental.facts().unresolved.len(), 1);
}

#[test]
fn content_edit_preserves_shared_containment() {
    assert_content_edit_preserves_shared_facts(None);
}

#[test]
fn content_edit_preserves_shared_file_node_on_overlay() {
    assert_content_edit_preserves_shared_facts(Some("semantic-capabilities"));
}

fn assert_content_edit_preserves_shared_facts(shared_file_node: Option<&str>) {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("v2");
    let path = "src/a.go";
    let repository = sha_id("shared-containment-repository");
    let file = sha_id("shared-containment-file");
    let mut contains = edge(&repository, &file);
    contains["relation"] = json!("contains");
    let mut shared_records = vec![
        node(&repository, "repository", ".lexicon-repository", "repo"),
        // The index stores this relationship in shared facts. The graph
        // assigns it to the target path because the source has no file owner.
        contains,
    ];
    if let Some(name) = shared_file_node {
        // File-scoped metadata with neither a span nor an explicit index owner.
        shared_records.push(node(&sha_id(name), "protocol", path, name));
    }
    let shared = write_object(&state, None, None, shared_records);
    let prepare = |source: &str| {
        let content_id = sha_id(source);
        let mut record = node(&file, "file", path, "a.go");
        record["content_id"] = json!(content_id);
        let object = write_object(&state, Some(path), Some(&content_id), vec![record]);
        write_snapshot(&state, source, &shared, &content_id, &object)
    };

    let first = prepare("shared-file-before");
    let before = publish(&state, &first, false, false, || Ok(())).unwrap();
    let second = prepare("shared-file-after");
    let updated = publish(&state, &second, false, false, || Ok(())).unwrap();

    let clean = compare_clean(&state, &second, &updated.pin.graph, Some(&before.pin.graph));
    let clean = RepositorySnapshot::open(clean.path().join("repository.manifest")).unwrap();
    let facts = clean.facts();
    assert_eq!(
        facts.nodes.len(),
        2 + usize::from(shared_file_node.is_some())
    );
    assert_eq!(facts.edges.len(), 1);
    assert_eq!(facts.edges[0].relation.as_str(), "contains");
    assert_eq!(updated.mode, "overlay", "fallback: {:?}", updated.fallback);
    let store = crate::Store::new(&state);
    let strict = crate::SnapshotLookup::load_nodes(&store, "CURRENT").unwrap();
    for term in ["repo", "a.go"].into_iter().chain(shared_file_node) {
        let expected = strict.resolve(term).unwrap();
        assert_eq!(store.resolve("CURRENT", term).unwrap(), expected);
    }
}

#[test]
fn content_edit_preserves_shared_relations_by_source() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("v2");
    let edited = "src/a.go";
    let unchanged = "src/b.go";
    let a = sha_id("shared-relations-a");
    let b = sha_id("shared-relations-b");
    let shared = write_object(
        &state,
        None,
        None,
        vec![
            node(
                &sha_id("shared-relations-repo"),
                "repository",
                ".lexicon-repository",
                "repo",
            ),
            // Without spans or explicit owners the functions and their relations
            // are shared index records. The graph owns each relation by its source.
            node(&a, "function", edited, "a"),
            node(&b, "function", unchanged, "b"),
            edge(&a, &b),
            edge(&b, &a),
            json!({
                "record": "unresolved",
                "source": a,
                "relation": "calls",
                "expression": "missing()",
                "reason": "dynamic-target"
            }),
        ],
    );
    let file = |path: &str, name: &str, content_id: &str| {
        let mut record = node(&sha_id(path), "file", path, name);
        record["content_id"] = json!(content_id);
        write_object(&state, Some(path), Some(content_id), vec![record])
    };
    let b_content = sha_id("unchanged");
    let b_object = file(unchanged, "b.go", &b_content);
    let prepare = |source: &str| {
        let content = sha_id(source);
        let object = file(edited, "a.go", &content);
        write_multi_file_snapshot(
            &state,
            source,
            &shared,
            &[
                (edited, &content, &object),
                (unchanged, &b_content, &b_object),
            ],
        )
    };
    let before = publish(&state, &prepare("before"), false, false, || Ok(())).unwrap();
    let second = prepare("after");
    let updated = publish(&state, &second, false, false, || Ok(())).unwrap();

    let clean = compare_clean(&state, &second, &updated.pin.graph, Some(&before.pin.graph));
    let control = RepositorySnapshot::open(clean.path().join("repository.manifest")).unwrap();
    assert_eq!(control.facts().edges.len(), 2);
    assert_eq!(control.facts().unresolved.len(), 1);
    assert_eq!(updated.mode, "overlay", "fallback: {:?}", updated.fallback);
    let overlay = crate::repository::RepositoryUpdateBase::open(
        updated.pin.graph.join("repository.manifest"),
    )
    .unwrap()
    .overlay_changes();
    assert_eq!(
        overlay,
        crate::snapshot::OverlayChanges::default(),
        "an incoming edge owned by the untouched source is not an overlay addition"
    );
}

#[test]
fn graph_export_uses_reported_file_languages_across_overlay_updates() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let shared = write_object(
        root,
        None,
        None,
        vec![node(
            &sha_id("repository"),
            "repository",
            ".lexicon-repository",
            "repo",
        )],
    );
    let file = |path: &str, language: &str, version: &str| {
        let content = sha_id(version);
        let mut record = node(&sha_id(path), "file", path, path);
        record["attributes"] = json!({"language":language});
        let object = write_object(root, Some(path), Some(&content), vec![record]);
        (content, object)
    };
    let stable = file("first.h", "c", "first");
    let mut old = None;
    for (version, language) in [("one", "cpp"), ("two", "c")] {
        let changed = file("next.h", language, version);
        let snapshot = write_multi_file_snapshot(
            root,
            version,
            &shared,
            &[
                ("first.h", &stable.0, &stable.1),
                ("next.h", &changed.0, &changed.1),
            ],
        );
        let publication = publish(root, &snapshot, false, false, || Ok(())).unwrap();
        let selected = publication.pin;
        if old.is_some() {
            assert_eq!(publication.mode, "overlay");
        }
        let languages = selected.source_languages().unwrap();
        assert_eq!(languages["first.h"], "c");
        assert_eq!(languages["next.h"], language);
        let store = crate::Store::new(root);
        let strict = crate::SnapshotLookup::load_nodes(&store, "CURRENT").unwrap();
        let packed = store.resolve("CURRENT", "next.h").unwrap();
        assert_eq!(packed, strict.resolve("next.h").unwrap());
        assert_eq!(packed.languages, vec!["go".to_owned()]); // File labels do not change the adapter.
        let graph = selected
            .protocol()
            .unwrap()
            .handle_line(r#"{"op":"export_graph"}"#);
        assert!(
            graph["result"]["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["path"] == "next.h" && node["language"] == language)
        );
        old.get_or_insert(selected);
    }
    assert_eq!(old.unwrap().source_languages().unwrap()["next.h"], "cpp");
}

#[test]
fn overlay_tracks_first_and_last_implementation_support() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("v2");
    let (value, convert) = (sha_id("Value"), sha_id("Convert"));
    let shared = write_object(
        &state,
        None,
        None,
        vec![
            node(&sha_id("repo"), "repository", ".lexicon-repository", "repo"),
            node(&value, "type", "domain.go", "Value"),
            node(&convert, "interface", "api.go", "Convert"),
        ],
    );
    let owner = |path: &str, present: bool| {
        let content = sha_id(&format!("{path}-{present}"));
        let mut records = vec![node(&sha_id(path), "file", path, path)];
        if present {
            let mut implementation = edge(&value, &convert);
            implementation["relation"] = json!("implements");
            implementation["span"] =
                json!({"path":path,"start_line":1,"start_column":1,"end_line":1,"end_column":2});
            records.push(implementation);
        }
        let object = write_object(&state, Some(path), Some(&content), records);
        (content, object)
    };
    for (step, (a, b)) in [
        (true, true),
        (false, true),
        (false, false),
        (true, false),
        (true, true),
        (true, false),
        (false, false),
        (false, true),
        (true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let (ac, ao) = owner("a.go", a);
        let (bc, bo) = owner("b.go", b);
        let snapshot = write_multi_file_snapshot(
            &state,
            &format!("revision-{step}"),
            &shared,
            &[("a.go", &ac, &ao), ("b.go", &bc, &bo)],
        );
        let updated = publish(&state, &snapshot, false, false, || Ok(())).unwrap();
        if step > 0 {
            assert_eq!(updated.mode, "overlay", "{step} {:?}", updated.fallback);
            compare_clean(&state, &snapshot, &updated.pin.graph, None);
        }
    }
}
