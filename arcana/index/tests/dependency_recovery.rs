#[path = "support/dependency_delta_fixture.rs"]
#[allow(dead_code)]
mod fixture;
mod support;

use arcana_index::{Analysis, SnapshotManifest, Store};
use fixture::{State, header, node, publish};
use support::TestDirectory;

#[test]
fn corrupt_candidate_refused_without_changing_prior_selection() {
    use std::fs;

    let directory = TestDirectory::new("delta-recover");
    let mut store = Store::new(&directory.path);
    let mut state = State::initial();
    let first = Analysis::new(header("full", &[], &[]), state.all_records());
    let entry = store
        .build_full_language(&first, &state.sources(), "python", "cfg", "fp")
        .unwrap();
    publish(&mut store, entry, 0);
    let original = store.current().unwrap().0;
    state.revisions.insert("a.py".into(), 2);
    state.files.insert(
        "a.py".into(),
        vec![node("node-a-new", Some("a.py"), "a.py")],
    );
    let changed = Analysis::new(
        header("incremental", &["a.py"], &[]),
        state.files["a.py"].clone(),
    );
    let (_, previous) = store.current().unwrap();
    let next = store
        .build_incremental_language(
            previous.language("python").unwrap(),
            &changed,
            &state.changed("a.py"),
            "cfg",
            "fp",
            &["a.py".into()],
            &[],
            false,
        )
        .unwrap();
    let hex = next.dependency_index_id.trim_start_matches("sha256:");
    let path = directory
        .path
        .join("topology/objects")
        .join(&hex[..2])
        .join(&hex[2..]);
    let intact = fs::read(&path).unwrap();
    let candidate = SnapshotManifest {
        version: 1,
        state_commit: "unused".into(),
        languages: Some(vec![next]),
    };
    fs::write(&path, b"corrupt").unwrap();
    assert!(store.prepare(&candidate).is_err());
    assert_eq!(store.current().unwrap().0, original);
    fs::write(path, intact).unwrap();
    let snapshot = store.prepare(&candidate).unwrap();
    assert_eq!(store.current().unwrap().0, original);
    assert!(!directory.path.join("CURRENT").exists());
    assert!(!directory.path.join("PENDING").exists());
    let store = store.selected(&snapshot).unwrap();
    assert_eq!(store.current().unwrap().0, snapshot);
    fs::rename(
        directory.path.join("objects"),
        directory.path.join("hidden-facts"),
    )
    .unwrap();
    assert!(
        !store
            .incremental_scope("python", &["a.py".into()])
            .unwrap()
            .full_required
    );
}

#[test]
fn complete_shared_replacement_merges_incremental_index() {
    let directory = TestDirectory::new("delta-shared-hard-cut");
    let store = Store::new(&directory.path);
    let state = State::initial();
    let full = Analysis::new(header("full", &[], &[]), state.all_records());
    let prior = store
        .build_full_language(&full, &state.sources(), "python", "cfg", "fp")
        .unwrap();
    let scoped = Analysis::new(
        header("incremental", &["a.py"], &[]),
        state.files["a.py"].clone(),
    );
    // `replace_shared` replaces the previous shared object by merging the
    // emitted shared records: records touched by the changed path are dropped
    // unless re-emitted, untouched shared records are retained.
    let entry = store
        .build_incremental_language(
            &prior,
            &scoped,
            &state.changed("a.py"),
            "cfg",
            "fp",
            &["a.py".into()],
            &[],
            true,
        )
        .unwrap();
    let shared = store.load_object(&entry.shared_object_id).unwrap();
    let names: Vec<&str> = shared
        .records
        .iter()
        .map(|record| match record {
            arcana_index::FactRecord::Node(node) => node.id.as_str(),
            _ => panic!("unexpected record in shared object"),
        })
        .collect();
    // `shared-a` lived on the touched path a.py and was not re-emitted;
    // `shared-e` on untouched e.py is retained.
    assert_eq!(names, ["shared-e"]);
    // The path shard and reverse links must forget shared-a along with the fact.
    let mut records = state.all_records();
    records.retain(
        |record| !matches!(record, arcana_index::FactRecord::Node(n) if n.id == "shared-a"),
    );
    let clean = store
        .build_full_language(
            &Analysis::new(header("full", &[], &[]), records),
            &state.sources(),
            "python",
            "cfg",
            "fp",
        )
        .unwrap();
    assert_eq!(entry.dependency_index_id, clean.dependency_index_id);
}
