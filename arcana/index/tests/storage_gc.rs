mod support;

use std::collections::BTreeSet;
use std::thread;
use std::time::Duration;

use arcana_index::{
    FactObject, FileEntry, GcOptions, LanguageEntry, SnapshotManifest, Store, content_id,
};

use support::TestDirectory;

#[test]
fn gc_preserves_current_retention_and_consumer_pin_and_supports_dry_run() {
    let root = TestDirectory::new("gc-plan");
    let mut store = Store::new(root.path.join("store"));

    let old_object = write_object(&store, "old.py");
    let pinned_object = write_object(&store, "pinned.py");
    let newest_object = write_object(&store, "newest.py");
    let unreachable = write_object(&store, "unreachable.py");

    let old = publish(&mut store, "old", &old_object);
    thread::sleep(Duration::from_millis(10));
    let pinned = publish(&mut store, "pinned", &pinned_object);
    thread::sleep(Duration::from_millis(10));
    let newest = publish(&mut store, "newest", &newest_object);

    let store = store.selected(&old).unwrap();

    let plan = store
        .plan_gc(
            GcOptions { keep_snapshots: 1 },
            &BTreeSet::from([pinned.clone()]),
        )
        .unwrap();
    assert_eq!(plan.current_snapshot, old);
    assert_eq!(
        plan.preserved_snapshots,
        sorted(vec![old.clone(), pinned.clone(), newest.clone()])
    );
    assert!(plan.delete_snapshots.is_empty());
    assert_eq!(plan.delete_objects, vec![unreachable.clone()]);

    let dry = store.execute_gc_locked(plan.clone(), true).unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.deleted_objects, vec![unreachable.clone()]);
    assert!(store.object_path(&unreachable).exists());

    let result = store.execute_gc_locked(plan, false).unwrap();
    assert!(!result.dry_run);
    assert_eq!(result.deleted_objects, vec![unreachable.clone()]);
    assert!(!store.object_path(&unreachable).exists());
    assert!(store.object_path(&old_object).exists());
    assert!(store.object_path(&pinned_object).exists());
    assert!(store.object_path(&newest_object).exists());
}

#[test]
fn gc_deletes_unpreserved_snapshot_and_objects() {
    let root = TestDirectory::new("gc-delete");
    let mut store = Store::new(root.path.join("store"));
    let old_object = write_object(&store, "old.py");
    let current_object = write_object(&store, "current.py");

    let old = publish(&mut store, "old", &old_object);
    let current = publish(&mut store, "current", &current_object);

    let dry = store
        .execute_gc_locked(
            store
                .plan_gc(GcOptions { keep_snapshots: 0 }, &BTreeSet::new())
                .unwrap(),
            true,
        )
        .unwrap();
    assert_eq!(dry.deleted_snapshots, vec![old.clone()]);
    assert_eq!(dry.deleted_objects, vec![old_object.clone()]);
    assert!(snapshot_path(&store, &old).exists());

    let result = store
        .execute_gc_locked(
            store
                .plan_gc(GcOptions { keep_snapshots: 0 }, &BTreeSet::new())
                .unwrap(),
            false,
        )
        .unwrap();
    assert_eq!(result.deleted_snapshots, vec![old.clone()]);
    assert!(!snapshot_path(&store, &old).exists());
    assert!(!store.object_path(&old_object).exists());
    assert_eq!(store.current().unwrap().0, current);
}

#[test]
fn execute_gc_rejects_changed_current_and_invalid_plan() {
    let root = TestDirectory::new("gc-current-change");
    let mut store = Store::new(root.path.join("store"));
    let old_object = write_object(&store, "old.py");
    let old = publish(&mut store, "old", &old_object);
    let planned = store
        .stage(&SnapshotManifest {
            version: 1,
            state_commit: "planned".into(),
            languages: Some(Vec::new()),
        })
        .unwrap();
    let plan = store
        .plan_gc(GcOptions::default(), &BTreeSet::new())
        .unwrap();
    assert_eq!(plan.current_snapshot, planned);

    store
        .stage(&SnapshotManifest {
            version: 1,
            state_commit: "changed".into(),
            languages: Some(Vec::new()),
        })
        .unwrap();
    assert!(store.execute_gc_locked(plan, false).is_err());
    assert!(snapshot_path(&store, &old).exists());

    let mut invalid = store
        .plan_gc(GcOptions::default(), &BTreeSet::new())
        .unwrap();
    invalid
        .delete_snapshots
        .push(invalid.current_snapshot.clone());
    assert!(store.execute_gc_locked(invalid, true).is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn preview_and_apply_refuse_redirected_object_shards() {
    let root = TestDirectory::new("gc-redirected-shard");
    let outside = root.path.join("outside");
    let mut store = Store::new(root.path.join("store"));
    let old_object = write_object(&store, "old.py");
    let old = publish(&mut store, "old", &old_object);
    let current_object = write_object(&store, "current.py");
    publish(&mut store, "current", &current_object);
    let preview = store
        .plan_gc(GcOptions::default(), &BTreeSet::new())
        .unwrap();
    let orphan = store.object_path(&old_object);
    let shard = orphan.parent().unwrap();
    std::fs::rename(shard, &outside).unwrap();
    support::redirect_directory(shard, &outside);
    let new_plan = store.plan_gc(GcOptions::default(), &BTreeSet::new());
    let dry_run = store.execute_gc_locked(preview.clone(), true);
    let apply = store.execute_gc_locked(preview, false);
    support::remove_directory_redirect(shard);
    assert!(new_plan.is_err());
    assert!(dry_run.is_err());
    assert!(apply.is_err());
    assert!(outside.join(orphan.file_name().unwrap()).is_file());
    assert!(snapshot_path(&store, &old).exists());
    std::fs::rename(outside, shard).unwrap();
    let plan = store
        .plan_gc(GcOptions::default(), &BTreeSet::new())
        .unwrap();
    store.execute_gc_locked(plan, false).unwrap();
    assert!(!orphan.exists());
    assert!(store.object_path(&current_object).exists());
}

fn write_object(store: &Store, owner: &str) -> String {
    store
        .write_object(&FactObject {
            version: 1,
            language: "python".into(),
            owner: owner.into(),
            source_content_id: content_id(owner.as_bytes()),
            adapter_version: "test".into(),
            schema_version: 1,
            analysis_config_id: "sha256:config".into(),
            records: Vec::new(),
        })
        .unwrap()
}

fn publish(store: &mut Store, state: &str, object: &str) -> String {
    store
        .stage(&SnapshotManifest {
            version: 1,
            state_commit: state.into(),
            languages: Some(vec![LanguageEntry {
                language: "python".into(),
                adapter_version: String::new(),
                adapter_fingerprint: String::new(),
                schema_version: 0,
                repository: String::new(),
                analysis_config_id: String::new(),
                shared_object_id: String::new(),
                dependency_index_id: String::new(),
                files: Some(vec![FileEntry {
                    path: "file.py".into(),
                    language: "python".into(),
                    content_id: String::new(),
                    object_id: object.into(),
                }]),
            }]),
        })
        .unwrap()
}

fn snapshot_path(store: &Store, id: &str) -> std::path::PathBuf {
    store
        .root()
        .join("snapshots")
        .join(format!("{}.json", id.trim_start_matches("sha256:")))
}

fn sorted(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values
}

use crate::support::Stage;
