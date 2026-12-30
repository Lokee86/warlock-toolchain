#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use arcana::lookup::{FindFilter, LookupNode};
use arcana::{AdapterHost, Arcana, Store};
use arcana_index::{FactRecord, SnapshotLookup};
use serde_json::{Value, json};
use support::{TestDirectory, scan_adapter::write};

fn initialize(repo: &Path, adapters: &Path) -> Arcana {
    fs::create_dir_all(adapters.join("rust")).unwrap();
    let mut host = AdapterHost::new(adapters);
    host.register("rust", Arc::new(arcana::adapters::rust::RustAdapter));
    Arcana::initialize_with_host(repo, host)
        .unwrap()
        .0
        .without_registered_consumers()
}

fn fixture(repo: &Path) {
    write(
        repo,
        "Cargo.toml",
        "[package]\nname = 'packed_fixture'\nversion = '0.1.0'\nedition = '2021'\n",
    );
    write(
        repo,
        "src/lib.rs",
        "mod alpha;\nmod beta;\npub fn entry() { let local_probe = 1; alpha::probe(); }\n",
    );
    write(
        repo,
        "src/alpha.rs",
        "pub struct Widget;\nimpl Widget { pub fn probe(&self) {} }\npub fn probe() {}\npub fn probe_extra() {}\n",
    );
    write(
        repo,
        "src/beta.rs",
        "pub fn probe() {}\npub fn unrelated() {}\n",
    );
}

fn cli(
    repo: &Path,
    snapshot: &str,
    command: &str,
    term: &str,
    flags: &[String],
) -> (i32, Vec<u8>, String) {
    let mut args = vec![
        command.into(),
        term.into(),
        "--repo".into(),
        repo.to_str().unwrap().into(),
        "--no-refresh".into(),
        "--snapshot".into(),
        snapshot.into(),
        "--json".into(),
    ];
    args.extend_from_slice(flags);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = arcana::commands::run(args, &mut out, &mut err);
    (code, out, String::from_utf8(err).unwrap())
}

fn node_json(entry: &LookupNode) -> Value {
    json!({
        "id": entry.node.id, "language": entry.primary_language(),
        "languages": entry.languages, "kind": entry.node.kind,
        "name": entry.node.name, "qualified_name": entry.node.qualified_name,
        "path": entry.node.path, "owner": entry.node.owner, "span": entry.node.span,
    })
}

fn assert_find(
    repo: &Path,
    store: &Store,
    snapshot: &str,
    strict: &SnapshotLookup,
    query: &str,
    filter: &FindFilter,
    limit: usize,
) {
    let expected = strict.find_filtered(query, filter, limit);
    assert_eq!(
        store.find_filtered(snapshot, query, filter, limit).unwrap(),
        expected,
        "{snapshot} {query:?} {filter:?} limit={limit}"
    );
    // CLI accepts positive bounded limits; Rust API also supports zero and larger limits.
    if query.trim().is_empty() || limit == 0 || limit > 200 {
        return;
    }
    let mut flags = vec!["--limit".into(), limit.to_string()];
    for (flag, value) in [
        ("--language", &filter.language),
        ("--kind", &filter.kind),
        ("--path", &filter.path),
    ] {
        if let Some(value) = value {
            flags.extend([flag.into(), value.clone()]);
        }
    }
    if filter.include_locals {
        flags.push("--all".into());
    }
    let (code, out, err) = cli(repo, snapshot, "find", query, &flags);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out).unwrap(),
        Value::Array(expected.iter().map(node_json).collect())
    );
}

fn assert_resolve(
    repo: &Path,
    store: &Store,
    snapshot: &str,
    strict: &SnapshotLookup,
    selector: &str,
) {
    let expected = strict.resolve(selector);
    let actual = store.resolve(snapshot, selector);
    let (code, out, err) = cli(repo, snapshot, "show", selector, &[]);
    match expected {
        Ok(node) => {
            assert_eq!(actual.unwrap(), node);
            assert_eq!(code, 0, "{err}");
            assert_eq!(
                serde_json::from_slice::<Value>(&out).unwrap(),
                node_json(&node)
            );
        }
        Err(expected) => {
            assert_eq!(actual.unwrap_err().to_string(), expected.to_string());
            assert_ne!(code, 0);
            assert_eq!(
                serde_json::from_str::<Value>(&err).unwrap()["message"],
                expected.to_string()
            );
        }
    }
}

fn assert_parity(handle: &Arcana, snapshot: &str) {
    let store = handle.store();
    let strict = SnapshotLookup::load_nodes(store, snapshot).unwrap();
    let filters = [
        FindFilter::default(),
        FindFilter {
            include_locals: true,
            ..FindFilter::default()
        },
        FindFilter {
            language: Some("rust".into()),
            ..FindFilter::default()
        },
        FindFilter {
            language: Some("python".into()),
            ..FindFilter::default()
        },
        FindFilter {
            kind: Some("function".into()),
            ..FindFilter::default()
        },
        FindFilter {
            path: Some("src/alpha.rs".into()),
            ..FindFilter::default()
        },
        FindFilter {
            language: Some("rust".into()),
            kind: Some("function".into()),
            path: Some("src/".into()),
            include_locals: true,
        },
    ];
    for query in [
        "probe",
        "PROBE",
        "probe_extra",
        "packed_fixture",
        "src/alpha.rs",
        "local_probe",
        "does_not_exist",
        "",
        "  ",
    ] {
        for filter in &filters {
            for limit in [0, 1, 3, 200, 1000] {
                assert_find(
                    handle.repository(),
                    store,
                    snapshot,
                    &strict,
                    query,
                    filter,
                    limit,
                );
            }
        }
    }
    for selector in [
        "probe",
        "does_not_exist",
        "src/alpha.rs",
        "sha256:0000000000000000000000000000000000000000000000000000000000000000",
    ] {
        assert_resolve(handle.repository(), store, snapshot, &strict, selector);
    }
    assert!(
        strict.resolve("probe").is_err(),
        "fixture must exercise ambiguous names"
    );
    let nodes = strict.find("probe", 200);
    assert!(nodes.len() >= 3);
    for node in nodes {
        for selector in [&node.node.id, &node.node.qualified_name] {
            assert_resolve(handle.repository(), store, snapshot, &strict, selector);
        }
    }
    // Shared facts have no file owner. Exercise any shared nodes independently
    // of whether their names happen to match the query matrix above.
    let selected = store.pin(snapshot).unwrap();
    let (_, manifest) = selected.current().unwrap();
    for entry in manifest.languages.unwrap_or_default() {
        if entry.shared_object_id.is_empty() {
            continue;
        }
        let object = store.load_object(&entry.shared_object_id).unwrap();
        for record in object.records {
            if let FactRecord::Node(node) = record {
                assert_resolve(handle.repository(), store, snapshot, &strict, &node.id);
            }
        }
    }
}

#[test]
fn managed_packed_lookup_matches_strict_facts_after_edits_rebuild_and_historical_selection() {
    let root = TestDirectory::new("packed-lookup-parity");
    let repo = root.path.join("repo");
    fixture(&repo);
    let handle = initialize(&repo, &root.path.join("adapters"));
    let first = handle.store().current().unwrap().0;
    let original = SnapshotLookup::load_nodes(handle.store(), "CURRENT")
        .unwrap()
        .find("probe", 200);
    assert_parity(&handle, "CURRENT");
    write(
        &repo,
        "src/alpha.rs",
        "pub struct Widget;\nimpl Widget { pub fn probe(&self) {} }\npub fn probe() { let changed_probe = 2; }\npub fn added_probe() {}\n",
    );
    let stored = SnapshotLookup::load_nodes(handle.store(), "CURRENT").unwrap();
    assert_find(
        &repo,
        handle.store(),
        "CURRENT",
        &stored,
        "probe",
        &FindFilter::default(),
        200,
    );
    assert_eq!(handle.store().current().unwrap().0, first);
    let changed = handle.scan().unwrap();
    assert_ne!(changed.snapshot_id, first);
    assert_parity(&handle, "CURRENT");
    assert_parity(&handle, &first);
    assert_eq!(
        handle
            .store()
            .find_filtered(
                &first,
                "probe",
                &FindFilter {
                    include_locals: true,
                    ..FindFilter::default()
                },
                200
            )
            .unwrap(),
        original
    );

    let clean_repo = root.path.join("clean");
    for path in ["Cargo.toml", "src/lib.rs", "src/alpha.rs", "src/beta.rs"] {
        write(
            &clean_repo,
            path,
            &fs::read_to_string(repo.join(path)).unwrap(),
        );
    }
    let clean = initialize(&clean_repo, &root.path.join("clean-adapters"));
    let filter = FindFilter {
        include_locals: true,
        ..FindFilter::default()
    };
    assert_eq!(
        handle
            .store()
            .find_filtered("CURRENT", "probe", &filter, 200)
            .unwrap(),
        clean
            .store()
            .find_filtered("CURRENT", "probe", &filter, 200)
            .unwrap()
    );
    let before = handle
        .store()
        .find_filtered("CURRENT", "probe", &filter, 200)
        .unwrap();
    handle.rebuild(&[]).unwrap();
    assert_eq!(
        handle
            .store()
            .find_filtered("CURRENT", "probe", &filter, 200)
            .unwrap(),
        before
    );
    assert_parity(&handle, "CURRENT");
}

#[test]
fn managed_lookup_rejects_damaged_packed_index() {
    let root = TestDirectory::new("packed-lookup-damaged-index");
    let repo = root.path.join("repo");
    fixture(&repo);
    let handle = initialize(&repo, &root.path.join("adapters"));
    let generation = handle
        .store()
        .pin("CURRENT")
        .unwrap()
        .pin
        .generation
        .clone();
    let packed = handle
        .state_root()
        .join("generations")
        .join(generation.strip_prefix("sha256:").unwrap())
        .join("index/lookup.bin");
    assert!(packed.is_file());
    // Warm readers first: cached lookup data must not conceal corruption.
    handle
        .store()
        .find_filtered("CURRENT", "probe", &FindFilter::default(), 1)
        .unwrap();
    fs::write(packed, b"damaged packed lookup").unwrap();
    assert!(
        handle
            .store()
            .find_filtered("CURRENT", "probe", &FindFilter::default(), 1)
            .is_err()
    );
    assert!(handle.store().resolve("CURRENT", "probe").is_err());
    assert_ne!(cli(&repo, "CURRENT", "find", "probe", &[]).0, 0);
}

#[test]
fn managed_lookup_reads_only_winner_objects_while_strict_lookup_authenticates_all_facts() {
    let root = TestDirectory::new("packed-lookup-object-isolation");
    let repo = root.path.join("repo");
    fixture(&repo);
    let handle = initialize(&repo, &root.path.join("adapters"));
    let store = handle.store();
    let strict = SnapshotLookup::load_nodes(store, "CURRENT").unwrap();
    let filter = FindFilter {
        path: Some("src/alpha.rs".into()),
        ..FindFilter::default()
    };
    let expected = strict.find_filtered("probe", &filter, 1);
    assert_eq!(expected.len(), 1);
    let (_, manifest) = store.current().unwrap();
    let files = manifest
        .languages
        .as_ref()
        .unwrap()
        .iter()
        .flat_map(|language| language.files.as_deref().unwrap_or_default())
        .collect::<Vec<_>>();
    let unrelated = files
        .iter()
        .find(|file| file.path == "src/beta.rs")
        .unwrap();
    let winner = files
        .iter()
        .find(|file| file.path == expected[0].node.path)
        .unwrap();
    let unrelated_path = store.object_path(&unrelated.object_id);
    let unrelated_bytes = fs::read(&unrelated_path).unwrap();
    fs::write(&unrelated_path, b"damaged unrelated fact").unwrap();
    assert_eq!(
        store.find_filtered("CURRENT", "probe", &filter, 1).unwrap(),
        expected
    );
    assert_eq!(
        store.resolve("CURRENT", &expected[0].node.id).unwrap(),
        expected[0]
    );
    let flags = vec![
        "--path".into(),
        "src/alpha.rs".into(),
        "--limit".into(),
        "1".into(),
    ];
    let (code, out, err) = cli(&repo, "CURRENT", "find", "probe", &flags);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out).unwrap(),
        json!([node_json(&expected[0])])
    );
    assert!(SnapshotLookup::load_nodes(store, "CURRENT").is_err());
    fs::write(&unrelated_path, unrelated_bytes).unwrap();
    fs::write(
        store.object_path(&winner.object_id),
        b"damaged winning fact",
    )
    .unwrap();
    assert!(store.find_filtered("CURRENT", "probe", &filter, 1).is_err());
    assert!(store.resolve("CURRENT", &expected[0].node.id).is_err());
    assert!(SnapshotLookup::load_nodes(store, "CURRENT").is_err());
    assert_ne!(cli(&repo, "CURRENT", "find", "probe", &flags).0, 0);
}
