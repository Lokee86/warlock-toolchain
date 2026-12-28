use super::*;
const GOLDEN_V1_HEX: &str = "4c584f424a0001000101110002676f076d61696e2e676f477368613235363a6262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626262626205312e302e30477368613235363a63636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363636363477368613235363a313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131310466696c65477368613235363a323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232320866756e6374696f6e046d61696e0964656d6f2e6d61696e08636f6e7461696e730166036628290e64796e616d69632d7461726765740563616c6c7301020304051802000306070202020200000008090a02020b010202010202070100020c0800060a01000d000e020f100800";
const GOLDEN_V2_HEX: &str = "4c584f424a00020001010900000005312e302e30000964656d6f2e6d61696e010d796e616d69632d746172676574000166010228290002676f00046d61696e04032e676f060801bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb0101cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc007a020001bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb0111111111111111111111111111111111111111111111111111111111111111110308010101000000000122222222222222222222222222222222222222222222222222222222222222220b0701010002010802010202090100010100020000010b0100040005010304000200";

const GOLDEN_JSON: &str = r#"{
  "version": 1,
  "language": "go",
  "owner": "main.go",
  "source_content_id": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  "adapter_version": "1.0.0",
  "schema_version": 1,
  "analysis_config_id": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
  "records": [
    {"content_id":"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","id":"sha256:1111111111111111111111111111111111111111111111111111111111111111","kind":"file","name":"main.go","owner":"main.go","path":"main.go","qualified_name":"main.go","record":"node"},
    {"id":"sha256:2222222222222222222222222222222222222222222222222222222222222222","kind":"function","name":"main","owner":"main.go","path":"main.go","qualified_name":"demo.main","record":"node","span":{"end_column":2,"end_line":2,"path":"main.go","start_column":1,"start_line":2}},
    {"owner":"main.go","record":"edge","relation":"contains","source":"sha256:2222222222222222222222222222222222222222222222222222222222222222","target":"sha256:1111111111111111111111111111111111111111111111111111111111111111"},
    {"candidate_name":"f","expression":"f()","owner":"main.go","reason":"dynamic-target","record":"unresolved","relation":"calls","source":"sha256:2222222222222222222222222222222222222222222222222222222222222222"}
  ]
}"#;

#[test]
fn v2_snapshot_streams_directly_to_the_compact_oracle() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let object = decode_hex(GOLDEN_V2_HEX);
    let object_id = write_object(&root, &object);
    let config = format!("sha256:{}", "cc".repeat(32));
    let content = format!("sha256:{}", "bb".repeat(32));
    let manifest = json!({
        "version": 1,
        "state_commit": "state",
        "languages": [{
            "language": "go",
            "adapter_version": "1.0.0",
            "adapter_fingerprint": "",
            "schema_version": 1,
            "repository": "repo",
            "analysis_config_id": config,
            "shared_object_id": "",
            "files": [{
                "path": "main.go",
                "language": "go",
                "content_id": content,
                "object_id": object_id
            }]
        }]
    });
    let snapshot_id = write_snapshot(&root, &manifest);

    let metadata = SnapshotMetadata::load(&root, &snapshot_id).unwrap();
    assert_eq!(metadata.id(), snapshot_id);
    assert!(
        metadata
            .visit(Pass::Nodes, None, |_| Ok::<_, StorageError>(()))
            .unwrap()
    );
    let (compact, warnings) = input::full(&metadata, &mut Default::default()).unwrap();
    assert!(warnings.is_empty());
    let compact_store = temp.path().join("compact.arcana");
    let compact_write = write_repository_store_compact(&compact_store, &compact).unwrap();
    let rich = RepositoryStore::open(&compact_store)
        .unwrap()
        .materialize_facts()
        .unwrap();
    assert_eq!(
        (rich.nodes.len(), rich.edges.len(), rich.unresolved.len()),
        (2, 1, 1)
    );
    let rich_store = temp.path().join("rich.arcana");
    write_repository_store(&rich_store, &rich).unwrap();
    assert_eq!(
        fs::read(&rich_store).unwrap(),
        fs::read(&compact_store).unwrap()
    );
    assert_eq!(
        compact_write.header.file_len,
        fs::metadata(&compact_store).unwrap().len()
    );

    let rich_graph = compile_repository_graph(&rich).unwrap();
    let compact_graph = compile_compact_repository_graph(&compact).unwrap();
    assert_eq!(compact_graph, rich_graph);
}

#[test]
fn json_fact_object_ingests_locally_into_compact_build() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("v2");
    fs::create_dir_all(root.join("objects")).unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();

    let config = sha_id("config");
    let node_id = sha_id("node");
    let object = serde_json::to_vec(&json!({
        "version": 1,
        "language": "go",
        "owner": "",
        "source_content_id": "",
        "adapter_version": "1",
        "schema_version": 1,
        "analysis_config_id": config,
        "records": [{
            "record": "node",
            "id": node_id,
            "kind": "repository",
            "path": "repo",
            "name": "repo",
            "qualified_name": "repo",
            "owner": null,
            "content_id": null
        }]
    }))
    .unwrap();
    let object_id = write_object(&root, &object);
    let manifest = json!({
        "version": 1,
        "state_commit": "state",
        "languages": [{
            "language": "go",
            "adapter_version": "1",
            "adapter_fingerprint": "",
            "schema_version": 1,
            "repository": "repo",
            "analysis_config_id": config,
            "shared_object_id": object_id,
            "files": []
        }]
    });
    let snapshot_id = write_snapshot(&root, &manifest);

    let metadata = SnapshotMetadata::load(&root, &snapshot_id).unwrap();
    assert!(
        !metadata
            .visit(Pass::Nodes, None, |_| Ok::<_, StorageError>(()))
            .unwrap()
    );
    let (compact, warnings) = input::full(&metadata, &mut Default::default()).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(
        (
            compact.node_count(),
            compact.edge_count(),
            compact.unresolved_count()
        ),
        (1, 0, 0)
    );
}

fn decode_hex(value: &str) -> Vec<u8> {
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (hex(pair[0]) << 4) | hex(pair[1]))
        .collect()
}

fn hex(value: u8) -> u8 {
    match value {
        b'0'..=b'9' => value - b'0',
        b'a'..=b'f' => value - b'a' + 10,
        _ => panic!("invalid hex"),
    }
}

#[test]
fn verified_passes_match_canonical_decoder_for_every_wire_version() {
    use arcana_index::reader::Event;
    use arcana_index::storage::decode_object;
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::create_dir(root.join("snapshots")).unwrap();
    for (bytes, v2) in [
        (decode_hex(GOLDEN_V1_HEX), false),
        (decode_hex(GOLDEN_V2_HEX), true),
        (GOLDEN_JSON.as_bytes().to_vec(), false),
    ] {
        let expected = decode_object(&bytes).unwrap();
        let object = write_object(root, &bytes);
        let mut manifest = one_file_manifest(
            "first",
            &expected.analysis_config_id,
            &expected.source_content_id,
            &object,
        );
        let entry = &mut manifest["languages"][0];
        entry["adapter_version"] = json!(expected.adapter_version);
        entry["files"][0]["path"] = json!("main.go");
        let id = write_snapshot(root, &manifest);
        let metadata = SnapshotMetadata::load(root, &id).unwrap();
        let mut actual = vec![];
        for pass in [Pass::Nodes, Pass::Relations] {
            let mut count = None;
            let mut seen = 0;
            let binary = metadata
                .visit(pass, None, |event| {
                    match event {
                        Event::Counts {
                            nodes,
                            edges,
                            unresolved,
                        } => {
                            assert_eq!(seen, 0);
                            assert_eq!(count.replace((nodes, edges, unresolved)), None);
                        }
                        Event::Record(fact) => {
                            assert_eq!(count, Some((2, 1, 1)));
                            assert_eq!(
                                matches!(fact, arcana_index::FactRecord::Node(_)),
                                pass == Pass::Nodes
                            );
                            actual.push(fact);
                            seen += 1;
                        }
                    }
                    Ok::<_, StorageError>(())
                })
                .unwrap();
            assert_eq!(binary, v2);
            assert_eq!(seen, 2);
        }
        assert_eq!(actual, expected.records);
        let mut corrupted = bytes;
        corrupted.push(1);
        assert!(decode_object(&corrupted).is_err());
        let entry = &mut manifest["languages"][0];
        entry["files"][0]["path"] = json!("wrong_owner.go");
        let id = write_snapshot(root, &manifest);
        let metadata = SnapshotMetadata::load(root, &id).unwrap();
        assert!(
            metadata
                .visit(Pass::Nodes, None, |_| -> Result<(), StorageError> {
                    panic!("unverified record")
                })
                .is_err()
        );
    }
}

#[test]
fn metadata_is_content_addressed_and_loads_without_decoding_objects() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("snapshots")).unwrap();
    let config = sha_id("config");
    let a = sha_id("a");
    let b = sha_id("b");
    let previous = one_file_manifest("old", &config, &a, &a);
    let first = write_snapshot(root, &previous);
    let old = SnapshotMetadata::load(root, &first).unwrap();
    let next = two_file_manifest("new", &config, &b, &b, &b, &b);
    let new_id = write_snapshot(root, &next);
    let new = SnapshotMetadata::load(root, &new_id).unwrap();
    let diff = new.changed_paths(&old);
    assert_eq!(diff.added, ["src/b.go"]);
    assert_eq!(diff.changed, ["src/a.go"]);
    assert_eq!(old.changed_paths(&new).removed, ["src/b.go"]);
    assert!(!old.shared_objects_changed(&new));
    let mut changed = next;
    changed["languages"][0]["shared_object_id"] = json!(a);
    let changed = SnapshotMetadata::load(root, &write_snapshot(root, &changed)).unwrap();
    assert!(changed.shared_objects_changed(&new));
    assert!(input::full(&old, &mut Default::default()).is_err());
    fs::write(arcana_index::Store::new(root).snapshot_path(&first), "{}").unwrap();
    assert!(SnapshotMetadata::load(root, &first).is_err());
}
