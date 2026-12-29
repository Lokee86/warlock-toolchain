use super::*;
#[test]
fn compact_delta_reads_only_selected_objects_and_resolves_unchanged_targets_from_base() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let config = sha_id("delta-config");
    let source = sha_id("delta-source");
    let target = sha_id("delta-target");
    let old_content = sha_id("delta-old-content");
    let new_content = sha_id("delta-new-content");
    let target_content = sha_id("delta-target-content");

    let old_source_object = write_json_object(
        &root,
        "go",
        Some("src/a.go"),
        Some(&old_content),
        &config,
        json!([
            node_record(&source, "src/a.go", "source"),
            edge_record(&source, &target)
        ]),
    );
    let new_source_object = write_json_object(
        &root,
        "go",
        Some("src/a.go"),
        Some(&new_content),
        &config,
        json!([
            node_record(&source, "src/a.go", "source"),
            edge_record(&source, &target)
        ]),
    );
    let target_object = write_json_object(
        &root,
        "go",
        Some("src/b.go"),
        Some(&target_content),
        &config,
        json!([node_record(&target, "src/b.go", "target")]),
    );

    let previous_manifest = two_file_manifest(
        "previous",
        &config,
        &old_content,
        &old_source_object,
        &target_content,
        &target_object,
    );
    let previous_id = write_snapshot(&root, &previous_manifest);
    let (previous, _) = input::full(
        &SnapshotMetadata::load(&root, &previous_id).unwrap(),
        &mut Default::default(),
    )
    .unwrap();
    let base_path = temp.path().join("base.arcana");
    write_repository_store_compact(&base_path, &previous).unwrap();

    let current_manifest = two_file_manifest(
        "current",
        &config,
        &new_content,
        &new_source_object,
        &target_content,
        &target_object,
    );
    let current_id = write_snapshot(&root, &current_manifest);
    let current = SnapshotMetadata::load(&root, &current_id).unwrap();

    remove_object(&root, &target_object);

    let changed_paths = vec!["src/a.go".to_owned()];
    let mut base = RepositoryStoreFile::open(&base_path).unwrap();
    let (delta, _) =
        input::delta(&current, &changed_paths, &mut base, &mut Default::default()).unwrap();

    assert_eq!(delta.node_count(), 1);
    assert_eq!(delta.edge_count(), 1);
    assert_eq!(delta.unresolved_count(), 0);
    assert_eq!(
        delta.owned_node_keys(&changed_paths),
        vec![NodeKey::from_identity(source.as_bytes())]
    );
    verify_compact_delta_node_set_from_store(&mut base, &delta, &changed_paths).unwrap();
}

#[test]
fn compact_delta_rejects_base_node_with_same_key_but_wrong_external_identity() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let config = sha_id("identity-config");
    let source = sha_id("identity-source");
    let target = sha_id("identity-target");
    let wrong_target = sha_id("wrong-identity");
    let source_content = sha_id("identity-source-content");
    let target_content = sha_id("identity-target-content");

    let source_object = write_json_object(
        &root,
        "go",
        Some("src/a.go"),
        Some(&source_content),
        &config,
        json!([
            node_record(&source, "src/a.go", "source"),
            edge_record(&source, &target)
        ]),
    );
    let target_object = write_json_object(
        &root,
        "go",
        Some("src/b.go"),
        Some(&target_content),
        &config,
        json!([node_record(&target, "src/b.go", "target")]),
    );
    let manifest = two_file_manifest(
        "identity-current",
        &config,
        &source_content,
        &source_object,
        &target_content,
        &target_object,
    );
    let id = write_snapshot(&root, &manifest);
    let current = SnapshotMetadata::load(&root, &id).unwrap();

    let base_path = temp.path().join("wrong-base.arcana");
    write_repository_store(
        &base_path,
        &RepositoryFacts::new(
            vec![NodeFact {
                key: NodeKey::from_identity(target.as_bytes()),
                external_identity: Some(wrong_target),
                kind: NodeKind::Function,
                path: "src/b.go".to_owned(),
                name: "target".to_owned(),
                qualified_name: "target".to_owned(),
                content_id: None,
                span: None,
            }],
            vec![],
        ),
    )
    .unwrap();

    remove_object(&root, &target_object);

    let mut base = RepositoryStoreFile::open(&base_path).unwrap();
    let error = input::delta(
        &current,
        &["src/a.go".to_owned()],
        &mut base,
        &mut Default::default(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        input::InputError::Graph(ProjectionError::UnknownRelationshipNode)
    ));
}

#[test]
fn compact_delta_node_set_verification_detects_changed_node_identity() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let config = sha_id("nodeset-config");
    let previous_node = sha_id("nodeset-previous");
    let current_node = sha_id("nodeset-current");
    let old_content = sha_id("nodeset-old-content");
    let new_content = sha_id("nodeset-new-content");

    let old_object = write_json_object(
        &root,
        "go",
        Some("src/a.go"),
        Some(&old_content),
        &config,
        json!([node_record(&previous_node, "src/a.go", "source")]),
    );
    let old_manifest = one_file_manifest("nodeset-old", &config, &old_content, &old_object);
    let old_id = write_snapshot(&root, &old_manifest);
    let (previous, _) = input::full(
        &SnapshotMetadata::load(&root, &old_id).unwrap(),
        &mut Default::default(),
    )
    .unwrap();
    let base_path = temp.path().join("nodeset-base.arcana");
    write_repository_store_compact(&base_path, &previous).unwrap();

    let new_object = write_json_object(
        &root,
        "go",
        Some("src/a.go"),
        Some(&new_content),
        &config,
        json!([node_record(&current_node, "src/a.go", "source")]),
    );
    let new_manifest = one_file_manifest("nodeset-new", &config, &new_content, &new_object);
    let new_id = write_snapshot(&root, &new_manifest);
    let current = SnapshotMetadata::load(&root, &new_id).unwrap();

    let changed_paths = vec!["src/a.go".to_owned()];
    let mut base = RepositoryStoreFile::open(&base_path).unwrap();
    let (delta, _) =
        input::delta(&current, &changed_paths, &mut base, &mut Default::default()).unwrap();
    let error =
        verify_compact_delta_node_set_from_store(&mut base, &delta, &changed_paths).unwrap_err();

    assert!(matches!(error, IncrementalError::NodeSetChanged { .. }));
}

#[test]
fn compact_delta_removed_path_requires_no_current_object() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let config = sha_id("removed-config");
    let remaining = sha_id("remaining-node");
    let remaining_content = sha_id("remaining-content");
    let remaining_object = write_json_object(
        &root,
        "go",
        Some("src/b.go"),
        Some(&remaining_content),
        &config,
        json!([node_record(&remaining, "src/b.go", "remaining")]),
    );
    let manifest = json!({
        "version": 1,
        "state_commit": "removed-current",
        "languages": [{
            "language": "go",
            "adapter_version": "1",
            "adapter_fingerprint": "",
            "schema_version": 1,
            "repository": "repo",
            "analysis_config_id": config,
            "shared_object_id": "",
            "files": [{
                "path": "src/b.go",
                "language": "go",
                "content_id": remaining_content,
                "object_id": remaining_object
            }]
        }]
    });
    let id = write_snapshot(&root, &manifest);
    let current = SnapshotMetadata::load(&root, &id).unwrap();

    remove_object(&root, &remaining_object);

    let base_path = temp.path().join("removed-base.arcana");
    write_repository_store(&base_path, &RepositoryFacts::default()).unwrap();
    let mut base = RepositoryStoreFile::open(&base_path).unwrap();
    let (delta, _) = input::delta(
        &current,
        &["src/deleted.go".to_owned()],
        &mut base,
        &mut Default::default(),
    )
    .unwrap();

    assert_eq!(delta.node_count(), 0);
    assert_eq!(delta.edge_count(), 0);
    assert_eq!(delta.unresolved_count(), 0);
}
