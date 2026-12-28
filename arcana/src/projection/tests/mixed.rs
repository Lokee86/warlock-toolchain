use super::*;
#[test]
fn graph_deduplicates_mixed_repository_and_preserves_typescript_exports_and_gdscript_signals() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let repository_id = sha_id("mixed-repository");
    let export_id = sha_id("typescript-export");
    let signal_id = sha_id("gdscript-signal");
    let caller_id = sha_id("typescript-caller");
    let callee_id = sha_id("gdscript-callee");
    let repository = json!({
        "record": "node",
        "id": repository_id,
        "kind": "repository",
        "path": ".lexicon-repository",
        "name": "example/mixed",
        "qualified_name": "example/mixed"
    });
    let gdscript_object = write_language_object(
        &root,
        "gdscript",
        vec![
            repository.clone(),
            json!({
                "record": "node",
                "id": signal_id,
                "kind": "signal",
                "path": "src/player.gd",
                "name": "finished",
                "qualified_name": "Player.finished"
            }),
            json!({
                "record": "node",
                "id": callee_id,
                "kind": "method",
                "path": "src/player.gd",
                "name": "finish",
                "qualified_name": "Player.finish"
            }),
        ],
    );
    let typescript_object = write_language_object(
        &root,
        "typescript",
        vec![
            repository,
            json!({
                "record": "node",
                "id": export_id,
                "kind": "export",
                "path": "src/api.ts",
                "name": "run",
                "qualified_name": "src/api.ts::run"
            }),
            json!({
                "record": "node",
                "id": caller_id,
                "kind": "function",
                "path": "src/api.ts",
                "name": "run",
                "qualified_name": "src/api.ts::run_impl"
            }),
            json!({
                "record": "edge",
                "relation": "calls",
                "source": caller_id,
                "target": callee_id
            }),
        ],
    );
    let manifest = json!({
        "version": 1,
        "state_commit": "state",
        "languages": [
            language_entry("gdscript", gdscript_object),
            language_entry("typescript", typescript_object)
        ]
    });
    let snapshot_id = write_snapshot(&root, &manifest);
    let published =
        crate::publication::publish(&root, &snapshot_id, false, false, || Ok(())).unwrap();
    // Shared graph nodes can coalesce even when the lookup contract
    // rejects two language labels for the same source identity.
    let store = crate::Store::new(&root);
    let strict = crate::SnapshotLookup::load_nodes(&store, "CURRENT")
        .err()
        .unwrap();
    let managed = store.resolve("CURRENT", &repository_id).unwrap_err();
    assert!(
        strict
            .to_string()
            .contains("conflicting lookup node identity")
    );
    assert_eq!(managed.to_string(), strict.to_string());
    let snapshot = crate::repository::RepositorySnapshot::open(
        published.pin.graph.join("repository.manifest"),
    )
    .unwrap();
    assert_eq!(
        snapshot
            .facts()
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Repository)
            .count(),
        1
    );
    assert!(
        snapshot
            .facts()
            .nodes
            .iter()
            .any(|node| node.kind == NodeKind::Export)
    );
    assert!(
        snapshot
            .facts()
            .nodes
            .iter()
            .any(|node| node.kind == NodeKind::Signal)
    );
    assert!(
        snapshot
            .facts()
            .edges
            .iter()
            .any(|edge| edge.relation == crate::repository::RelationKind::Calls)
    );
}

fn write_language_object(root: &Path, language: &str, records: Vec<serde_json::Value>) -> String {
    let object = json!({
        "version": 1,
        "language": language,
        "owner": "",
        "source_content_id": "",
        "adapter_version": "1",
        "schema_version": 1,
        "analysis_config_id": sha_id("config"),
        "records": records
    });
    let bytes = serde_json::to_vec(&object).unwrap();
    write_object(root, &bytes)
}

fn language_entry(language: &str, object_id: String) -> serde_json::Value {
    json!({
        "language": language,
        "adapter_version": "1",
        "schema_version": 1,
        "repository": "example/mixed",
        "analysis_config_id": sha_id("config"),
        "shared_object_id": object_id,
        "files": []
    })
}
