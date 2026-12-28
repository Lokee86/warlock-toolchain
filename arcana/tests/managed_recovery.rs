#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;

use arcana::managed::{Arcana, GcOptions, ScanReport};
use arcana_index::AdapterHost;
use support::{TestDirectory, scan_adapter::write};

fn fixture(name: &str) -> (TestDirectory, Arcana, ScanReport) {
    let tmp = TestDirectory::new(name);
    let repo = tmp.path.join("repo");
    write(&repo, "main.py", "value = 1\n");
    let (handle, initial) =
        Arcana::initialize_with_host(&repo, AdapterHost::new(tmp.path.join("adapters"))).unwrap();
    (tmp, handle, initial)
}

#[test]
fn abandoned_candidate_recovery_discards_only_the_owned_stage() {
    let (_tmp, handle, initial) = fixture("recover-before-commit");
    let state = handle.state_root();
    let transaction = ".txn-01234567890123456789";
    let stage = state.join("generations").join(transaction);
    write(&stage, "transaction", transaction);
    write(&stage, "partial", "incomplete");
    let journal = serde_json::json!({
        "transaction": transaction,
        "base": initial.generation,
        "snapshot_id": initial.snapshot_id,
        "candidate": null
    });
    fs::write(state.join("PENDING"), journal.to_string()).unwrap();
    assert!(handle.garbage_collect(GcOptions::default(), false).is_err());
    let recovered = handle.scan().unwrap();
    assert_eq!(recovered.generation, initial.generation);
    assert_eq!(recovered.snapshot_id, initial.snapshot_id);
    assert!(!stage.exists());
    assert!(!state.join("PENDING").exists());
    assert_eq!(handle.scan().unwrap().generation, initial.generation);
}

#[test]
fn unrelated_or_malformed_journals_never_move_the_pointer_or_delete_files() {
    let (tmp, handle, initial) = fixture("refuse-unowned-stage");
    let state = handle.state_root();
    let transaction = ".txn-01234567890123456789";
    let stage = state.join("generations").join(transaction);
    write(&stage, "transaction", "different transaction");
    write(&tmp.path, "protected", "unchanged");
    for token in [transaction, "../../protected"] {
        let journal = serde_json::json!({
            "transaction": token,
            "base": initial.generation,
            "snapshot_id": initial.snapshot_id,
            "candidate": null
        });
        fs::write(state.join("PENDING"), journal.to_string()).unwrap();
        assert!(handle.scan().is_err());
        assert_eq!(handle.store().current().unwrap().0, initial.snapshot_id);
        assert_eq!(
            fs::read_to_string(stage.join("transaction")).unwrap(),
            "different transaction"
        );
        assert_eq!(
            fs::read_to_string(tmp.path.join("protected")).unwrap(),
            "unchanged"
        );
        assert!(state.join("PENDING").exists());
    }
}

#[test]
fn recovery_preserves_both_paths_when_staging_and_candidate_exist() {
    let (_tmp, handle, initial) = fixture("refuse-ambiguous-candidate");
    let state = handle.state_root();
    let transaction = ".txn-01234567890123456789";
    let stage = state.join("generations").join(transaction);
    write(&stage, "transaction", transaction);
    let name = "a".repeat(64);
    let candidate = state.join("generations").join(&name);
    write(&candidate, "manifest.json", "unrelated");
    let journal = serde_json::json!({
        "transaction": transaction,
        "base": initial.generation,
        "snapshot_id": initial.snapshot_id,
        "candidate": format!("sha256:{name}")
    });
    let pending = state.join("PENDING");
    let bytes = serde_json::to_vec(&journal).unwrap();
    fs::write(&pending, &bytes).unwrap();
    assert!(handle.scan().is_err());
    assert_eq!(fs::read(&pending).unwrap(), bytes);
    assert_eq!(
        fs::read_to_string(stage.join("transaction")).unwrap(),
        transaction
    );
    assert_eq!(
        fs::read_to_string(candidate.join("manifest.json")).unwrap(),
        "unrelated"
    );
    assert_eq!(handle.store().current().unwrap().0, initial.snapshot_id);
}

#[test]
fn live_reader_keeps_old_generation_and_stale_gc_plans_are_rejected() {
    let (_tmp, handle, initial) = fixture("gc-leases");
    let old = handle.store().pin("CURRENT").unwrap();
    let stale = handle.store().plan_gc(GcOptions::default()).unwrap();
    write(handle.repository(), "main.py", "value = 2\n");
    let next = handle.scan().unwrap();
    assert_ne!(next.generation, initial.generation);
    assert!(handle.store().execute_gc(stale, false).is_err());
    let plan = handle.store().plan_gc(GcOptions::default()).unwrap();
    assert!(plan.delete_snapshots.contains(&initial.snapshot_id));
    assert!(handle.store().execute_gc(plan.clone(), false).is_err());
    assert_eq!(old.current().unwrap().0, initial.snapshot_id);
    assert!(old.pin.graph.is_dir());
    drop(old);
    handle.store().execute_gc(plan, false).unwrap();
    assert!(handle.store().pin(&initial.snapshot_id).is_err());
    assert_eq!(handle.store().current().unwrap().0, next.snapshot_id);
}

#[test]
fn retained_snapshot_can_be_read_when_the_current_graph_is_damaged() {
    let (_tmp, handle, first) = fixture("read-history-after-current-damage");
    write(handle.repository(), "main.py", "value = 2\n");
    let current = handle.scan().unwrap();
    assert_ne!(first.snapshot_id, current.snapshot_id);
    let broken = handle
        .state_root()
        .join("generations")
        .join(current.generation.trim_start_matches("sha256:"))
        .join("graph/graph.arcana");
    fs::remove_file(broken).unwrap();

    assert!(handle.store().pin("CURRENT").is_err());
    assert!(handle.store().pin(&current.snapshot_id).is_err());
    let historical = handle.store().pin(&first.snapshot_id).unwrap();
    assert_eq!(historical.pin.generation, first.generation);
    assert_eq!(historical.current().unwrap().0, first.snapshot_id);
}

#[test]
fn no_op_verifies_referenced_facts_before_returning_existing() {
    let (_tmp, handle, initial) = fixture("verify-existing");
    let (_, manifest) = handle.store().current().unwrap();
    let files = manifest.language("python").unwrap().files.as_ref().unwrap();
    let object = handle.store().object_path(&files[0].object_id);
    let bytes = fs::read(&object).unwrap();
    fs::write(&object, b"damaged").unwrap();
    assert!(handle.scan().is_err());
    fs::write(&object, bytes).unwrap();
    assert_eq!(handle.scan().unwrap().generation, initial.generation);
}

#[cfg(any(unix, windows))]
#[test]
fn gc_refuses_redirected_vectors_before_deleting_history() {
    let (tmp, handle, initial) = fixture("gc-vector-redirect");
    write(handle.repository(), "main.py", "value = 2\n");
    handle.scan().unwrap();
    let state = handle.state_root();
    let name = initial.generation.trim_start_matches("sha256:");
    let history = state.join("history").join(name);
    let vectors = state.join("vectors").join(name);
    fs::create_dir_all(&vectors).unwrap();
    let preview = handle.store().plan_gc(GcOptions::default()).unwrap();
    let outside = tmp.path.join("outside");
    write(&outside, "protected", "unchanged");
    let link = vectors.join("redirect");
    support::redirect_directory(&link, &outside);
    let new_plan = handle.store().plan_gc(GcOptions::default());
    let apply = handle.store().execute_gc(preview, false);
    support::remove_directory_redirect(&link);
    assert!(new_plan.is_err());
    assert!(apply.is_err());
    assert!(history.is_file());
    assert_eq!(
        fs::read_to_string(outside.join("protected")).unwrap(),
        "unchanged"
    );
}

#[test]
fn gc_resumes_interrupted_retirement_without_claiming_other_directories() {
    let (tmp, handle, first) = fixture("gc-retirement");
    write(handle.repository(), "main.py", "value = 2\n");
    let current = handle.scan().unwrap();
    let state = handle.state_root();
    let generations = state.join("generations");
    let name = first.generation.trim_start_matches("sha256:");
    let retired = generations.join(format!(".retired-{name}"));
    fs::remove_file(state.join("history").join(name)).unwrap();
    fs::rename(generations.join(name), &retired).unwrap();
    fs::remove_file(retired.join("graph/graph.arcana")).unwrap();

    let live_name = current.generation.trim_start_matches("sha256:");
    let unrelated = generations.join(format!(".retired-{live_name}"));
    write(&unrelated, "foreign", "untouched");
    for file in ["manifest.json", "transaction"] {
        fs::copy(generations.join(live_name).join(file), unrelated.join(file)).unwrap();
    }
    let unknown = generations.join(format!(".retired-{}", "e".repeat(64)));
    assert_ne!(unknown, retired);
    assert_ne!(unknown, unrelated);
    write(&unknown, "foreign", "untouched");

    let other = tmp.path.join("foreign-checkout");
    write(&other, "main.py", "value = 3\n");
    assert!(Arcana::open_at(&other, state, None).is_err());
    assert!(retired.join("transaction").exists());

    let plan = handle.store().plan_gc(GcOptions::default()).unwrap();
    assert!(plan.delete_snapshots.contains(&first.snapshot_id));
    assert!(retired.exists());
    handle.store().execute_gc(plan, false).unwrap();
    assert!(!retired.exists());
    assert_eq!(
        fs::read_to_string(unrelated.join("foreign")).unwrap(),
        "untouched"
    );
    assert_eq!(
        fs::read_to_string(unknown.join("foreign")).unwrap(),
        "untouched"
    );
    assert_eq!(handle.store().current().unwrap().0, current.snapshot_id);
}

#[test]
fn malformed_unknown_and_mismatched_consumer_receipts_block_deletion() {
    let (_tmp, handle, first) = fixture("consumer-pins");
    write(handle.repository(), "main.py", "value = 2\n");
    let second = handle.scan().unwrap();
    let stale = handle.store().plan_gc(GcOptions::default()).unwrap();
    let state = handle.state_root();
    let unknown = format!("sha256:{}", "0".repeat(64));
    for directory in ["consumer-state", "consumer-pending"] {
        let path = state.join(directory).join("probe.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for contents in ["{", "{}", r#"{"snapshot_id":"not-an-id"}"#] {
            fs::write(&path, contents).unwrap();
            assert!(handle.store().plan_gc(GcOptions::default()).is_err());
        }
        let receipt = |generation: &str| arcana::managed::ConsumerSuccessState {
            version: arcana::managed::CONSUMER_STATE_VERSION,
            snapshot_id: first.snapshot_id.clone(),
            generation: generation.to_owned(),
            delivery_id: unknown.clone(),
        };
        for generation in [&unknown, &second.generation] {
            fs::write(&path, serde_json::to_vec(&receipt(generation)).unwrap()).unwrap();
            assert!(handle.store().plan_gc(GcOptions::default()).is_err());
        }
        fs::write(
            &path,
            serde_json::to_vec(&receipt(&first.generation)).unwrap(),
        )
        .unwrap();
        assert!(handle.store().execute_gc(stale.clone(), false).is_err());
        let plan = handle.store().plan_gc(GcOptions::default()).unwrap();
        assert!(plan.preserved_snapshots.contains(&first.snapshot_id));
        assert!(!plan.delete_generations.contains(&first.generation));
        fs::remove_file(path).unwrap();
    }
    let mut forged = stale.clone();
    forged.delete_generations.push(second.generation.clone());
    assert!(handle.store().execute_gc(forged, false).is_err());
    let result = handle.store().execute_gc(stale, false).unwrap();
    assert!(result.deleted_generations.contains(&first.generation));
    assert!(result.deleted_snapshots.contains(&first.snapshot_id));
}
