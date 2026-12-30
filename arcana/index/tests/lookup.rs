mod support;
use arcana_index::{
    ANALYSIS_CONFIG_ID, EdgeRecord, FactObject, FactRecord, FileEntry, FindFilter, LanguageEntry,
    LookupDirection, LookupError, LookupReference, NodeRecord, SnapshotLookup, SnapshotManifest,
    StorageError, Store, UnresolvedRecord, content_id, node_id, reader::SnapshotMetadata,
};
use support::{Stage, TestDirectory};

#[test]
fn finds_resolves_and_reports_direct_snapshot_evidence() {
    let root = TestDirectory::new("lookup");
    let mut store = Store::new(root.path.join("state"));

    let caller = id("caller");
    let target = id("target");
    let possible = id("possible");
    let other_target = id("other-target");

    let first = write_object(
        &store,
        "a.py",
        vec![
            node(&caller, "caller", "pkg.caller", "a.py"),
            edge(&caller, &target, "calls", "a.py"),
            edge(&caller, &possible, "possible-calls", "a.py"),
            edge(&caller, &possible, "references", "a.py"),
            unresolved(&caller, "calls", "dynamic()", "a.py"),
        ],
    );
    let second = write_object(
        &store,
        "b.py",
        vec![
            node(&target, "target", "pkg.target", "b.py"),
            node(&possible, "choice", "pkg.choice", "b.py"),
            node(&other_target, "target", "other.target", "b.py"),
        ],
    );
    let snapshot = publish(&mut store, vec![first, second]);
    let lookup = SnapshotLookup::load(&store, "CURRENT").unwrap();

    assert_eq!(lookup.snapshot_id(), snapshot);
    let found = lookup.find("pkg.target", 10);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].node.id, target);
    assert_eq!(lookup.resolve("pkg.caller").unwrap().node.id, caller);

    match lookup.resolve("target").unwrap_err() {
        LookupError::Ambiguous { candidates, .. } => assert_eq!(candidates.len(), 2),
        error => panic!("unexpected error: {error}"),
    }

    let refs = lookup.refs(&caller, 10).unwrap();
    assert_eq!(refs.len(), 4);
    assert!(refs.iter().any(|value| matches!(
        value,
        LookupReference::Edge(edge)
            if edge.direction == LookupDirection::Outgoing
                && edge.edge.relation == "references"
    )));

    let calls = lookup.calls(&caller, 10).unwrap();
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().any(|value| matches!(
        value,
        LookupReference::Edge(edge) if edge.edge.relation == "calls"
    )));
    assert!(calls.iter().any(|value| matches!(
        value,
        LookupReference::Edge(edge) if edge.edge.relation == "possible-calls"
    )));
    assert!(calls.iter().any(|value| matches!(
        value,
        LookupReference::Unresolved(value)
            if value.record.relation == "calls" && value.record.expression == "dynamic()"
    )));
    assert!(!calls.iter().any(|value| matches!(
        value,
        LookupReference::Edge(edge) if edge.edge.relation == "references"
    )));

    let incoming = lookup.calls(&target, 10).unwrap();
    assert!(matches!(
        &incoming[0],
        LookupReference::Edge(edge) if edge.direction == LookupDirection::Incoming
    ));
}

#[test]
fn grep_requires_relationships_and_uses_manifest_file_identity() {
    let root = TestDirectory::new("grep");
    let mut store = Store::new(root.path.join("state"));
    let file = write_object(&store, "a.py", vec![]);
    publish(&mut store, vec![file]);
    std::fs::write(root.path.join("a.py"), "a.py").unwrap();
    let options = arcana_index::GrepOptions {
        pattern: "a".into(),
        ..Default::default()
    };
    let nodes = SnapshotLookup::load_nodes(&store, "CURRENT").unwrap();
    assert_eq!(
        nodes.grep(&root.path, &options).unwrap_err(),
        LookupError::RelationshipsNotLoaded.to_string()
    );
    let lookup = SnapshotLookup::load(&store, "CURRENT").unwrap();
    let result = lookup.grep(&root.path, &options).unwrap();
    assert_eq!(result.total_hits, 1);
    assert!(result.groups[0].symbol.is_none());
}

#[test]
fn find_is_ranked_case_insensitively_and_bounded() {
    let root = TestDirectory::new("lookup-find");
    let mut store = Store::new(root.path.join("state"));
    let file = write_object(
        &store,
        "main.py",
        vec![
            node(&id("alpha"), "Alpha", "pkg.Alpha", "main.py"),
            node(&id("alphabet"), "Alphabet", "pkg.Alphabet", "main.py"),
            node(&id("other"), "other", "pkg.alpha_helper", "main.py"),
        ],
    );
    publish(&mut store, vec![file]);

    let lookup = SnapshotLookup::load(&store, "CURRENT").unwrap();
    let found = lookup.find("alpha", 2);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].node.name, "Alpha");
    assert_eq!(found[1].node.name, "Alphabet");
    assert!(lookup.find("", 10).is_empty());
    assert!(lookup.find("alpha", 0).is_empty());
}

#[test]
fn repeated_node_lookups_preserve_metadata_recheck_every_object_and_follow_selection() {
    let root = TestDirectory::new("lookup-reuse");
    let mut store = Store::new(root.path.join("state"));
    let mut record = node(&id("foo"), "foo", "pkg.foo", "a.py");
    if let FactRecord::Node(n) = &mut record {
        n.content_id = Some(content_id(b"a.py"));
        n.attributes = Some(serde_json::json!({"tags": ["abc", "def"]}));
    }
    let a = write_object(&store, "a.py", vec![record]);
    let b = write_object(
        &store,
        "b.py",
        vec![node(&id("bar"), "bar", "pkg.bar", "b.py")],
    );
    let first = publish(&mut store, vec![a.clone(), b.clone()]);
    let complete = SnapshotLookup::load(&store, "CURRENT").unwrap();
    for selector in ["foo", "pkg.bar", "pkg.foo"] {
        let nodes = SnapshotLookup::load_nodes(&store, "CURRENT").unwrap();
        assert_eq!(
            nodes.resolve(selector).unwrap(),
            complete.resolve(selector).unwrap()
        );
        assert_eq!(nodes.find(selector, 1), complete.find(selector, 1));
        assert!(matches!(
            nodes.refs(selector, 1),
            Err(LookupError::RelationshipsNotLoaded)
        ));
    }

    let other = store.object_path(&b.object_id);
    let saved = std::fs::read(&other).unwrap();
    std::fs::write(&other, b"corrupt").unwrap();
    assert!(matches!(
        SnapshotLookup::load_nodes(&store, "CURRENT"),
        Err(LookupError::Storage(StorageError::Verification(_)))
    ));
    std::fs::write(other, saved).unwrap();
    publish(&mut store, vec![a]);
    assert!(
        SnapshotLookup::load_nodes(&store, "CURRENT")
            .unwrap()
            .find("bar", 1)
            .is_empty()
    );
    assert_eq!(
        SnapshotLookup::load_nodes(&store, &first)
            .unwrap()
            .find("bar", 1),
        complete.find("bar", 1)
    );
}

#[cfg(any(unix, windows))]
#[test]
fn warm_lookup_rejects_redirected_object_ancestors() {
    let root = TestDirectory::new("lookup-redirect");
    let mut store = Store::new(root.path.join("state"));
    let a = write_object(
        &store,
        "a.py",
        vec![node(&id("foo"), "foo", "pkg.foo", "a.py")],
    );
    let path = store.object_path(&a.object_id);
    publish(&mut store, vec![a]);
    for dir in path.ancestors().skip(1).take(2) {
        SnapshotLookup::load_nodes(&store, "CURRENT").unwrap();
        let backup = root.path.join("original");
        std::fs::rename(dir, &backup).unwrap();
        support::redirect_directory(dir, &backup);
        let result = SnapshotLookup::load_nodes(&store, "CURRENT");
        support::remove_directory_redirect(dir);
        std::fs::rename(&backup, dir).unwrap();
        assert!(result.is_err());
    }
}

#[test]
fn shared_nodes_merge_adapter_labels_and_filter_by_any_label() {
    let root = TestDirectory::new("lookup-shared-labels");
    let mut store = Store::new(root.path.join("state"));
    let shared = id("shared");
    let shared_node = node(&shared, "shared", "pkg.shared", ".lexicon-repository");
    let gdscript_only = id("gdscript-only");
    let gdscript = write_shared_object(
        &store,
        "gdscript",
        vec![
            shared_node.clone(),
            node(&gdscript_only, "only", "pkg.only", "src/player.gd"),
        ],
    );
    let typescript = write_shared_object(&store, "typescript", vec![shared_node]);
    publish_languages(
        &mut store,
        vec![
            language_entry("gdscript", gdscript),
            language_entry("typescript", typescript),
        ],
    );

    let nodes = SnapshotLookup::load_nodes(&store, "CURRENT").unwrap();
    let resolved = nodes.resolve(&shared).unwrap();
    assert_eq!(resolved.languages, vec!["gdscript", "typescript"]);
    assert_eq!(resolved.node.id, shared);
    for language in ["gdscript", "typescript", "GDSCRIPT"] {
        let filter = FindFilter {
            language: Some(language.into()),
            ..Default::default()
        };
        let found = nodes.find_filtered("pkg.shared", &filter, 10);
        assert_eq!(found.len(), 1, "{language}");
        assert_eq!(found[0].node.id, shared);
    }
    let python = FindFilter {
        language: Some("python".into()),
        ..Default::default()
    };
    assert!(nodes.find_filtered("pkg.shared", &python, 10).is_empty());
    assert_eq!(
        nodes.resolve(&gdscript_only).unwrap().languages,
        vec!["gdscript"]
    );
}

#[test]
fn shared_nodes_reject_conflicting_records_across_adapters() {
    let root = TestDirectory::new("lookup-shared-conflict");
    let mut store = Store::new(root.path.join("state"));
    let shared = id("shared");
    let gdscript = write_shared_object(
        &store,
        "gdscript",
        vec![node(&shared, "shared", "pkg.shared", ".lexicon-repository")],
    );
    let typescript = write_shared_object(
        &store,
        "typescript",
        vec![node(&shared, "other", "pkg.other", ".lexicon-repository")],
    );
    publish_languages(
        &mut store,
        vec![
            language_entry("gdscript", gdscript),
            language_entry("typescript", typescript),
        ],
    );
    let err = SnapshotLookup::load_nodes(&store, "CURRENT").unwrap_err();
    assert!(err.to_string().contains("conflicting lookup node identity"));
}

#[test]
fn sorted_nodes_reject_conflicting_ids() {
    let root = TestDirectory::new("lookup-duplicate-id");
    let mut store = Store::new(root.path.join("state"));
    let a = write_object(
        &store,
        "a.py",
        vec![node(&id("foo"), "foo", "pkg.foo", "a.py")],
    );
    let b = write_object(
        &store,
        "b.py",
        vec![node(&id("foo"), "other", "pkg.other", "b.py")],
    );
    publish(&mut store, vec![a, b]);
    let err = SnapshotLookup::load_nodes(&store, "CURRENT").unwrap_err();
    assert!(err.to_string().contains("conflicting lookup node identity"));
}

#[test]
fn lookup_and_metadata_reject_the_same_authenticated_invalid_manifests() {
    let root = TestDirectory::new("lookup-manifest-validation");
    let mut store = Store::new(root.path.join("state"));
    let a = write_object(&store, "a.py", vec![]);
    let b = write_object(&store, "b.py", vec![]);
    let valid = publish(&mut store, vec![a, b]);
    let manifest = store.load_snapshot(&valid).unwrap();
    SnapshotMetadata::load(store.root(), &valid).unwrap();
    SnapshotLookup::load(&store, &valid).unwrap();

    let mut empty_state = manifest.clone();
    empty_state.state_commit.clear();
    assert_invalid_manifest(&store, &empty_state, "state_commit");

    let mut unordered_files = manifest.clone();
    unordered_files.languages.as_mut().unwrap()[0]
        .files
        .as_mut()
        .unwrap()
        .reverse();
    assert_invalid_manifest(&store, &unordered_files, "file ordering");

    let mut unordered_languages = manifest;
    let languages = unordered_languages.languages.as_mut().unwrap();
    let mut second = languages[0].clone();
    second.language = "java".into();
    second.files = None;
    languages.push(second);
    assert_invalid_manifest(&store, &unordered_languages, "language ordering");
}

fn assert_invalid_manifest(store: &Store, manifest: &SnapshotManifest, expected: &str) {
    let bytes = serde_json::to_vec(manifest).unwrap();
    let id = content_id(&[b"lexicon:snapshot:v1\0".as_slice(), bytes.as_slice()].concat());
    std::fs::write(store.snapshot_path(&id), bytes).unwrap();
    // Make sure rejection comes from metadata validation after authentication.
    assert_eq!(store.load_snapshot(&id).unwrap(), *manifest);
    assert!(matches!(
        SnapshotMetadata::load(store.root(), &id),
        Err(StorageError::InvalidObject(reason)) if reason == expected
    ));
    assert!(matches!(
        SnapshotLookup::load(store, &id),
        Err(LookupError::Storage(StorageError::InvalidObject(reason))) if reason == expected
    ));
    let selected = store.selected(&id).unwrap();
    assert!(matches!(
        SnapshotLookup::load_nodes(&selected, "CURRENT"),
        Err(LookupError::Storage(StorageError::InvalidObject(reason))) if reason == expected
    ));
}

fn id(name: &str) -> String {
    node_id("python", "function", name)
}

fn node(id: &str, name: &str, qualified_name: &str, path: &str) -> FactRecord {
    FactRecord::Node(NodeRecord {
        attributes: None,
        content_id: None,
        id: id.into(),
        kind: "function".into(),
        name: name.into(),
        owner: Some(path.into()),
        path: path.into(),
        qualified_name: qualified_name.into(),
        span: None,
    })
}

fn edge(source: &str, target: &str, relation: &str, path: &str) -> FactRecord {
    FactRecord::Edge(EdgeRecord {
        attributes: None,
        owner: Some(path.into()),
        relation: relation.into(),
        source: source.into(),
        span: None,
        target: target.into(),
    })
}

fn unresolved(source: &str, relation: &str, expression: &str, path: &str) -> FactRecord {
    FactRecord::Unresolved(UnresolvedRecord {
        attributes: None,
        candidate_name: Some("dynamic".into()),
        candidate_namespace: None,
        expression: expression.into(),
        owner: Some(path.into()),
        reason: "dynamic-target".into(),
        relation: relation.into(),
        source: source.into(),
        span: None,
    })
}

fn write_object(store: &Store, path: &str, records: Vec<FactRecord>) -> FileEntry {
    let source_content_id = content_id(path.as_bytes());
    let object = FactObject {
        version: 1,
        language: "python".into(),
        owner: path.into(),
        source_content_id: source_content_id.clone(),
        adapter_version: "test".into(),
        schema_version: 1,
        analysis_config_id: ANALYSIS_CONFIG_ID.into(),
        records,
    };
    let object_id = store.write_object(&object).unwrap();
    FileEntry {
        path: path.into(),
        language: "python".into(),
        content_id: source_content_id,
        object_id,
    }
}

fn write_shared_object(store: &Store, language: &str, records: Vec<FactRecord>) -> String {
    let object = FactObject {
        version: 1,
        language: language.into(),
        owner: String::new(),
        source_content_id: String::new(),
        adapter_version: "test".into(),
        schema_version: 1,
        analysis_config_id: ANALYSIS_CONFIG_ID.into(),
        records,
    };
    store.write_object(&object).unwrap()
}

fn language_entry(language: &str, shared_object_id: String) -> LanguageEntry {
    LanguageEntry {
        language: language.into(),
        adapter_version: "test".into(),
        adapter_fingerprint: String::new(),
        schema_version: 1,
        repository: "repo".into(),
        analysis_config_id: ANALYSIS_CONFIG_ID.into(),
        shared_object_id,
        dependency_index_id: String::new(),
        files: Some(Vec::new()),
    }
}

fn publish_languages(store: &mut Store, languages: Vec<LanguageEntry>) -> String {
    store
        .stage(&SnapshotManifest {
            version: 1,
            state_commit: "state".into(),
            languages: Some(languages),
        })
        .unwrap()
}

fn publish(store: &mut Store, files: Vec<FileEntry>) -> String {
    store
        .stage(&SnapshotManifest {
            version: 1,
            state_commit: "state".into(),
            languages: Some(vec![LanguageEntry {
                language: "python".into(),
                adapter_version: "test".into(),
                adapter_fingerprint: String::new(),
                schema_version: 1,
                repository: "repo".into(),
                analysis_config_id: ANALYSIS_CONFIG_ID.into(),
                shared_object_id: String::new(),
                dependency_index_id: String::new(),
                files: Some(files),
            }]),
        })
        .unwrap()
}
