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
    let store = crate::Store::new(&root);
    let strict = crate::SnapshotLookup::load_nodes(&store, "CURRENT").unwrap();
    let shared = strict.resolve("example/mixed").unwrap();
    assert_eq!(shared.node.id, repository_id);
    assert_eq!(shared.languages, vec!["gdscript", "typescript"]);
    assert_eq!(store.resolve("CURRENT", "example/mixed").unwrap(), shared);
    for selector in [
        "src/api.ts::run",
        "src/api.ts::run_impl",
        "Player.finished",
        "Player.finish",
    ] {
        assert_eq!(
            store.resolve("CURRENT", selector).unwrap(),
            strict.resolve(selector).unwrap(),
            "{selector}"
        );
    }
    for language in ["gdscript", "typescript"] {
        let filter = crate::lookup::FindFilter {
            language: Some(language.into()),
            ..Default::default()
        };
        let expected = strict.find_filtered("example/mixed", &filter, 10);
        assert_eq!(expected.len(), 1);
        assert_eq!(expected[0].node.id, repository_id);
        assert_eq!(
            store
                .find_filtered("CURRENT", "example/mixed", &filter, 10)
                .unwrap(),
            expected
        );
    }
    let missing = crate::lookup::FindFilter {
        language: Some("python".into()),
        ..Default::default()
    };
    assert!(
        strict
            .find_filtered("example/mixed", &missing, 10)
            .is_empty()
    );
    assert!(
        store
            .find_filtered("CURRENT", "example/mixed", &missing, 10)
            .unwrap()
            .is_empty()
    );
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = crate::commands::run(
        vec![
            "find".into(),
            "example/mixed".into(),
            "--state".into(),
            directory.path().to_str().unwrap().into(),
            "--no-refresh".into(),
            "--json".into(),
        ],
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0, "{}", String::from_utf8(stderr).unwrap());
    let items: Vec<serde_json::Value> = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], repository_id);
    assert_eq!(items[0]["language"], "gdscript");
    assert_eq!(items[0]["languages"], json!(["gdscript", "typescript"]));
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

#[test]
fn graph_publication_rejects_conflicting_shared_repository_records() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let repository_id = sha_id("mixed-conflict-repository");
    let repository = |name: &str| {
        json!({
            "record": "node",
            "id": repository_id,
            "kind": "repository",
            "path": ".lexicon-repository",
            "name": name,
            "qualified_name": name
        })
    };
    let gdscript_object =
        write_language_object(&root, "gdscript", vec![repository("example/mixed")]);
    let typescript_object =
        write_language_object(&root, "typescript", vec![repository("example/other")]);
    let manifest = json!({
        "version": 1,
        "state_commit": "state",
        "languages": [
            language_entry("gdscript", gdscript_object),
            language_entry("typescript", typescript_object)
        ]
    });
    let snapshot_id = write_snapshot(&root, &manifest);
    let error =
        crate::publication::publish(&root, &snapshot_id, false, false, || Ok(())).unwrap_err();
    assert!(
        error.to_string().contains("conflicting definition"),
        "{error}"
    );
    assert!(!root.join("CURRENT").exists());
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
