use super::fixtures::*;
use super::*;
use std::collections::BTreeSet;

fn candidate(root: &Path, revision: &str) -> String {
    let path = "src/a.go";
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
    let content = sha_id(revision);
    let object = write_object(
        root,
        Some(path),
        Some(&content),
        vec![node(&sha_id(revision), "function", path, revision)],
    );
    write_snapshot(root, revision, &shared, &content, &object)
}

fn commit(root: &Path, revision: &str) -> Publication {
    publish(root, &candidate(root, revision), false, false, || Ok(())).unwrap()
}

#[test]
fn older_builder_cannot_shadow_a_retained_rebuild() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let first = commit(root, "first").pin;
    let mut legacy =
        manifest::Manifest::read(first.graph.parent().unwrap(), &first.generation).unwrap();
    legacy.builder -= 1;
    legacy.lookup = None;
    let bytes = serde_json::to_vec(&legacy).unwrap();
    let id = manifest::identity(&bytes);
    let dir = generation_dir(root, &id).unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("manifest.json"), bytes).unwrap();
    let old = digest(&id).unwrap();
    fs::write(root.join("history").join(old), &first.snapshot_id).unwrap();
    commit(root, "next");

    let order = [old.into(), digest(&first.generation).unwrap().into()];
    assert_eq!(
        history_match(root, &order, &first.snapshot_id)
            .unwrap()
            .generation,
        first.generation
    );
    assert_eq!(
        pin_snapshot(root, &first.snapshot_id).unwrap().generation,
        first.generation
    );
    assert_eq!(
        lookup_snapshot(root, &first.snapshot_id)
            .unwrap()
            .generation(),
        first.generation
    );
    assert!(pin(root, Some(&id)).is_err());
}

#[test]
fn pinned_pair_survives_commits_and_reclamation_waits_for_readers() {
    let directory = tempfile::tempdir().unwrap();
    let root = &directory.path().join("v2");
    let first = commit(root, "first");
    assert_eq!(first.mode, "rebuild");
    let old = first.pin;
    assert_eq!(
        fs::read_to_string(root.join("CURRENT")).unwrap(),
        format!("{}\n", old.generation)
    );
    assert_ne!(old.generation, old.snapshot_id);
    assert_eq!(
        pin_graph_path(&old.graph).unwrap().unwrap().generation,
        old.generation
    );
    assert!(pin_graph_path(directory.path()).unwrap().is_none());
    let next = commit(root, "next");
    assert_eq!(next.mode, "rebuild");
    assert_eq!(next.fallback.as_deref(), Some("changed-node-set"));
    assert_eq!(pin(root, None).unwrap().generation, next.pin.generation);
    assert_eq!(
        pin_snapshot(root, &old.snapshot_id).unwrap().generation,
        old.generation
    );
    assert_eq!(
        pin(root, Some(&old.generation)).unwrap().snapshot_id,
        old.snapshot_id
    );
    assert!(pin(root, Some(&sha_id("unknown"))).is_err());
    assert!(pin(root, Some("../escape")).is_err());
    let export = old
        .protocol()
        .unwrap()
        .handle_line(r#"{"op":"export_graph"}"#);
    let nodes = export["result"]["nodes"].as_array().unwrap();
    assert!(
        nodes
            .iter()
            .any(|node| node["name"] == "first" && node["language"] == "go")
    );
    assert!(nodes.iter().all(|node| node["name"] != "next"));
    let retained = BTreeSet::from([next.pin.snapshot_id.clone()]);
    drop(next);
    assert_eq!(
        reclamation_guard(root).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    let expired = old.generation.clone();
    drop(old);
    let guard = reclamation_guard(root).unwrap();
    let protected = BTreeSet::new();
    let preview = graph_deletions(root, &retained, &protected).unwrap();
    assert_eq!(
        prune_graphs(root, &retained, &protected, &preview, &guard).unwrap(),
        1
    );
    drop(guard);
    assert!(pin(root, Some(&expired)).is_err());
    assert!(retained.contains(&pin(root, None).unwrap().snapshot_id));
}

#[test]
fn cancellation_before_first_and_later_commit_does_not_publish() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let snapshot_id = candidate(root, "one");
    let cancel = || Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
    for prior in [None, Some("one")] {
        let old = prior.map(|revision| commit(root, revision).pin.generation.clone());
        for force in [false, true] {
            let err = publish(root, &snapshot_id, force, false, cancel).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::Interrupted);
            assert_eq!(pointer(root).unwrap(), old);
            assert!(!journal::pending(root).unwrap());
            assert_eq!(
                fs::read_dir(root.join("generations")).unwrap().count(),
                usize::from(old.is_some())
            );
        }
    }
}

#[test]
fn abrupt_exit_preserves_only_committed_consumer_intents() {
    const CHILD: &str = "ARCANA_TEST_OUTBOX_EXIT";
    if let Ok(point) = std::env::var(CHILD) {
        let point = match point.as_str() {
            "intents" => "intents",
            "committed" => "committed",
            _ => panic!("invalid checkpoint"),
        };
        FAULT.set(Some((point, Fault::Exit)));
        let root = std::env::current_dir().unwrap();
        let snapshot = std::env::var("ARCANA_TEST_OUTBOX_SNAPSHOT").unwrap();
        let _ = publish(&root, &snapshot, false, false, || Ok(()));
        panic!("checkpoint not reached");
    }
    for point in ["intents", "committed"] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let old = commit(root, "first").pin;
        crate::managed::add_consumer_definition(
            root,
            "hook.json",
            &crate::managed::ConsumerDefinition {
                version: 1,
                command: "unused".into(),
                args: vec![],
                timeout_nanos: 0,
            },
        )
        .unwrap();
        let next = candidate(root, "second");
        let exit = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "publication::recovery_tests::abrupt_exit_preserves_only_committed_consumer_intents", "--nocapture"])
            .current_dir(root).env(CHILD, point).env("ARCANA_TEST_OUTBOX_SNAPSHOT", &next)
            .status().unwrap();
        assert_eq!(exit.code(), Some(73));
        let pending_dir = root.join("consumer-pending");
        assert_eq!(fs::read_dir(&pending_dir).unwrap().count(), 1);
        recover(root).unwrap();
        let receipts: Vec<_> = fs::read_dir(&pending_dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        if point == "intents" {
            assert!(receipts.is_empty());
            assert_eq!(pointer(root).unwrap(), Some(old.generation.clone()));
        } else {
            let selected = pin(root, None).unwrap();
            let receipt: crate::managed::ConsumerSuccessState =
                serde_json::from_slice(&fs::read(&receipts[0]).unwrap()).unwrap();
            assert_eq!(receipt.generation, selected.generation);
            assert_eq!(receipt.snapshot_id, next);
            assert_eq!(
                publish(root, &next, false, false, || Ok(())).unwrap().mode,
                "existing"
            );
            assert_eq!(fs::read_dir(&pending_dir).unwrap().count(), 1);
        }
    }
}

#[test]
fn interrupted_install_is_discarded_and_after_commit_bookkeeping_is_replayed_once() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let old = commit(root, "first").pin;
    let next = candidate(root, "second");
    // Unwinding here simulates a process exit after rename and before CURRENT.
    let _ = std::panic::catch_unwind(|| {
        let _ = publish(root, &next, false, false, || panic!("interrupted"));
    });
    assert!(journal::pending(root).unwrap());
    assert_eq!(pin(root, None).unwrap().generation, old.generation);
    assert!(reclamation_guard(root).is_err());
    let pending: journal::Journal =
        serde_json::from_slice(&fs::read(root.join("PENDING")).unwrap()).unwrap();
    let uncommitted = pending.candidate.as_ref().unwrap();
    assert!(pin(root, Some(uncommitted)).is_err());
    assert_eq!(recover(root).unwrap(), None);
    assert!(!generation_dir(root, uncommitted).unwrap().exists());
    assert_eq!(pin(root, None).unwrap().generation, old.generation);

    let published = commit(root, "second").pin;
    let directory = generation_dir(root, &published.generation).unwrap();
    let manifest = manifest::Manifest::read(&directory, &published.generation).unwrap();
    let journal = journal::Journal {
        transaction: manifest.transaction,
        base: Some(old.generation.clone()),
        snapshot_id: next.clone(),
        candidate: Some(published.generation.clone()),
    };
    fs::remove_file(
        root.join("history")
            .join(digest(&published.generation).unwrap()),
    )
    .unwrap();
    journal.write(root).unwrap();
    assert_eq!(recover(root).unwrap(), Some(next));
    assert_eq!(recover(root).unwrap(), None);
    assert_eq!(pin(root, None).unwrap().generation, published.generation);
}

#[test]
fn journal_recovery_refuses_unowned_or_ambiguous_state() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let published = commit(root, "first").pin;
    let mut record = journal::Journal {
        transaction: "../unrelated".into(),
        base: Some(published.generation.clone()),
        snapshot_id: published.snapshot_id.clone(),
        candidate: None,
    };
    record.write(root).unwrap();
    assert!(recover(root).is_err());
    record.transaction = format!(".txn-{}", "a".repeat(20));
    let stage = root.join("generations").join(&record.transaction);
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("transaction"), "unrelated").unwrap();
    record.write(root).unwrap();
    assert!(recover(root).is_err());
    assert!(stage.exists());
    fs::write(stage.join("transaction"), &record.transaction).unwrap();
    record.base = Some(sha_id("other"));
    record.write(root).unwrap();
    assert!(recover(root).is_err());
    assert!(stage.exists());
    record.base = Some(published.generation.clone());
    record.write(root).unwrap();
    assert!(recover(root).unwrap().is_none());
    assert!(!stage.exists());
    assert_eq!(pin(root, None).unwrap().generation, published.generation);
}

#[test]
fn corruption_never_becomes_a_noop_or_an_incremental_fallback() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let first = commit(root, "first").pin;
    let current = first.generation.clone();
    let next = candidate(root, "new");
    let metadata = index(root, &first.snapshot_id).unwrap();
    let object =
        arcana_index::Store::new(root).object_path(&metadata.languages()[0].shared_object_id);
    let bytes = fs::read(&object).unwrap();
    fs::write(&object, b"corrupt").unwrap();
    for id in [&first.snapshot_id, &next] {
        assert!(publish(root, id, false, false, || Ok(())).is_err());
        assert_eq!(pointer(root).unwrap().as_ref(), Some(&current));
    }
    fs::write(&object, bytes).unwrap();
    let unchanged = publish(root, &first.snapshot_id, false, false, || Ok(())).unwrap();
    assert_eq!(unchanged.mode, "existing");
    assert_eq!(unchanged.pin.generation, current);
    for file in [
        "graph.arcana",
        "graph.manifest",
        "repository.arcana",
        "repository.manifest",
        "lexicon.snapshot",
        "../index/languages.json",
    ] {
        let path = first.graph.join(file);
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, b"damaged").unwrap();
        assert!(pin(root, None).is_err(), "{file}");
        for id in [&first.snapshot_id, &next] {
            assert!(
                publish(root, id, false, false, || Ok(())).is_err(),
                "{file}"
            );
        }
        assert_eq!(pointer(root).unwrap().as_ref(), Some(&current));
        fs::write(&path, bytes).unwrap();
    }
    fs::write(root.join("CURRENT"), "../other\n").unwrap();
    assert!(pin(root, None).is_err());
    assert!(publish(root, &next, false, false, || Ok(())).is_err());
}

#[test]
fn forced_rebuild_repairs_a_broken_graph_without_trusting_a_bad_head() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let prior = commit(root, "first").pin;
    fs::remove_file(prior.graph.join("graph.manifest")).unwrap();
    assert!(current(root).is_err());
    let snapshot = current_index_id_for_rebuild(root).unwrap().unwrap();
    assert_eq!(snapshot, prior.snapshot_id);
    let error = publish(root, &snapshot, true, false, || {
        Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert!(!journal::pending(root).unwrap());
    let repaired = publish(root, &snapshot, true, false, || Ok(())).unwrap();
    assert_ne!(repaired.pin.generation, prior.generation);
    assert_eq!(pin(root, None).unwrap().snapshot_id, snapshot);
    fs::write(
        repaired.pin.graph.parent().unwrap().join("manifest.json"),
        "{}",
    )
    .unwrap();
    assert!(current_index_id_for_rebuild(root).is_err());
}

#[test]
fn rebuilding_one_semantic_snapshot_does_not_require_unbounded_physical_history() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let first = commit(root, "same").pin;
    let id = first.snapshot_id.clone();
    let old = first.generation.clone();
    drop(first);
    let second = publish(root, &id, true, false, || Ok(()))
        .unwrap()
        .pin
        .generation
        .clone();
    let latest = publish(root, &id, true, false, || Ok(()))
        .unwrap()
        .pin
        .generation
        .clone();
    let retained = BTreeSet::from([id.clone()]);
    let protected = BTreeSet::from([old.clone()]);
    let plan = graph_deletions(root, &retained, &protected).unwrap();
    assert_eq!(plan, std::slice::from_ref(&second));
    let guard = reclamation_guard(root).unwrap();
    assert!(prune_graphs(root, &retained, &BTreeSet::new(), &plan, &guard).is_err());
    assert_eq!(
        prune_graphs(root, &retained, &protected, &plan, &guard).unwrap(),
        1
    );
    drop(guard);
    assert_eq!(pin_snapshot(root, &id).unwrap().generation, latest);
    assert_eq!(pin(root, Some(&old)).unwrap().snapshot_id, id);
    assert!(pin(root, Some(&second)).is_err());
}

#[test]
fn committed_pair_remains_available_when_history_bookkeeping_fails() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    // A regular file prevents creation of the history directory after commit.
    let history = root.join("history");
    fs::write(&history, b"occupied").unwrap();
    let committed = commit(root, "first");
    assert!(committed.cleanup_pending);
    assert_eq!(
        pin(root, None).unwrap().generation,
        committed.pin.generation
    );
    assert!(journal::pending(root).unwrap());
    assert!(recover(root).is_err());
    assert_eq!(
        pin(root, None).unwrap().generation,
        committed.pin.generation
    );
    fs::remove_file(history).unwrap();
    assert_eq!(
        recover(root).unwrap().as_deref(),
        Some(committed.pin.snapshot_id.as_str())
    );
    assert!(!journal::pending(root).unwrap());
    assert_eq!(
        check_history(root, &committed.pin.generation).unwrap(),
        committed.pin.snapshot_id
    );
}

#[test]
fn concurrent_reader_cannot_observe_an_installed_candidate_before_commit() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let old = commit(root, "first").pin;
    let second = candidate(root, "second");
    let mut during = None;
    let new = publish(root, &second, false, false, || {
        let pending: journal::Journal = serde_json::from_slice(&fs::read(root.join("PENDING"))?)?;
        assert!(generation_dir(root, pending.candidate.as_deref().unwrap())?.is_dir());
        during = Some(std::thread::scope(|scope| {
            scope.spawn(|| pin(root, None)).join().unwrap()
        })?);
        Ok(())
    })
    .unwrap();
    let during = during.unwrap();
    assert_eq!(during.generation, old.generation);
    assert_eq!(during.snapshot_id, old.snapshot_id);
    assert_eq!(pin(root, None).unwrap().generation, new.pin.generation);
    assert_ne!(during.generation, new.pin.generation);
    assert_eq!(
        during.protocol().unwrap().handle_line(r#"{"op":"stats"}"#)["ok"],
        true
    );
}

#[cfg(unix)]
#[test]
fn redirected_generation_components_never_bind_a_pin() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let old = commit(root, "first").pin;
    let original = old.graph.join("repository.arcana");
    let redirect = root.join("copy");
    fs::rename(&original, &redirect).unwrap();
    symlink(&redirect, &original).unwrap();
    assert!(pin(root, None).is_err());
    assert!(publish(root, &old.snapshot_id, false, false, || Ok(())).is_err());
    assert!(redirect.is_file());
}

// Faults are per test thread, one-shot, and compiled out of regular builds.
#[derive(Clone, Copy)]
enum Fault {
    Error(io::ErrorKind),
    Exit,
}

thread_local! {
    static FAULT: std::cell::Cell<Option<(&'static str, Fault)>> = const { std::cell::Cell::new(None) };
}

pub(super) fn checkpoint(point: &str) -> io::Result<()> {
    if let Some((expected, fault)) = FAULT.get()
        && point == expected
    {
        FAULT.set(None);
        return match fault {
            Fault::Error(kind) => Err(kind.into()),
            Fault::Exit => std::process::exit(73),
        };
    }
    Ok(())
}

fn assert_visible_pair(root: &Path, name: &str, snapshot: &str) {
    let current = pin(root, None).unwrap();
    assert_eq!(current.snapshot_id, snapshot);
    index(root, snapshot).unwrap().verify_objects().unwrap();
    let exported = current
        .protocol()
        .unwrap()
        .handle_line(r#"{"op":"export_graph"}"#);
    let nodes = exported["result"]["nodes"].as_array().unwrap();
    let symbols = nodes
        .iter()
        .filter(|n| n["kind"] == "function")
        .map(|n| n["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(symbols, [name]);
}

fn check_recovery(root: &Path, old: &Pin, next: &str, committed: bool) {
    let (name, id) = if committed {
        ("second", next)
    } else {
        ("first", old.snapshot_id.as_str())
    };
    assert_visible_pair(root, name, id);
    recover(root).unwrap();
    assert_visible_pair(root, name, id);
    assert!(!journal::pending(root).unwrap());
    assert_eq!(
        fs::read_dir(root.join("generations")).unwrap().count(),
        if committed { 2 } else { 1 }
    );
    assert_eq!(
        pin(root, Some(&old.generation)).unwrap().snapshot_id,
        old.snapshot_id
    );
    assert!(recover(root).unwrap().is_none());
}

#[test]
fn publication_io_failures_respect_the_commit_point() {
    use io::ErrorKind::{PermissionDenied, StorageFull};
    for (point, kind) in [
        ("stage-flush", StorageFull),
        ("stage", PermissionDenied),
        ("manifest", StorageFull),
        ("install", PermissionDenied),
        ("installed", StorageFull),
        ("head", PermissionDenied),
        ("committed", StorageFull),
        ("history", PermissionDenied),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let old = commit(root, "first").pin;
        let next = candidate(root, "second");
        FAULT.set(Some((point, Fault::Error(kind))));
        let result = publish(root, &next, false, false, || Ok(()));
        assert!(FAULT.take().is_none(), "missed fault {point}");
        let committed = matches!(point, "committed" | "history");
        if committed {
            let publication = result.unwrap();
            assert!(publication.cleanup_pending);
            assert_eq!(publication.pin.snapshot_id, next);
        } else {
            assert_eq!(result.expect_err(point).kind(), kind);
            assert!(!journal::pending(root).unwrap());
        }
        check_recovery(root, &old, &next, committed);
    }
}

#[test]
fn abrupt_writer_exit_recovers_a_complete_pair() {
    const CHILD: &str = "ARCANA_TEST_CRASH_AT";
    const POINTS: [&str; 4] = ["stage", "install", "installed", "committed"];
    if let Ok(requested) = std::env::var(CHILD) {
        let point = POINTS.into_iter().find(|p| *p == requested).unwrap();
        let root = std::env::current_dir().unwrap();
        let next = std::env::var("ARCANA_TEST_CANDIDATE").unwrap();
        FAULT.set(Some((point, Fault::Exit)));
        let _ = publish(&root, &next, false, false, || Ok(()));
        panic!("did not stop at {point}");
    }
    for point in POINTS {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let old = commit(root, "first").pin;
        let next = candidate(root, "second");
        // Exiting inside the writer skips unwinding and TempDir cleanup.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "publication::recovery_tests::abrupt_writer_exit_recovers_a_complete_pair",
                "--nocapture",
            ])
            .current_dir(root)
            .env(CHILD, point)
            .env("ARCANA_TEST_CANDIDATE", &next)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(73), "{point}: {output:?}");
        assert!(journal::pending(root).unwrap());
        if point != "committed" {
            // Interrupt rollback after payload deletion, then retry it.
            FAULT.set(Some(("rollback", Fault::Error(io::ErrorKind::Interrupted))));
            assert_eq!(
                recover(root).unwrap_err().kind(),
                io::ErrorKind::Interrupted
            );
            let pending: journal::Journal =
                serde_json::from_slice(&fs::read(root.join("PENDING")).unwrap()).unwrap();
            let stage = root.join("generations").join(&pending.transaction);
            assert!(stage.join("transaction").is_file());
            assert!(!stage.join("graph").exists());
            assert_eq!(
                stage.join("manifest.json").is_file(),
                pending.candidate.is_some()
            );
        }
        check_recovery(root, &old, &next, point == "committed");
    }
}

#[test]
fn retained_history_uses_a_readable_pair_in_either_order() {
    for damaged in 0..2 {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let first = commit(root, "old").pin;
        let id = first.snapshot_id.clone();
        let second = publish(root, &id, true, false, || Ok(())).unwrap().pin;
        let mut generations = [first.generation.clone(), second.generation.clone()];
        drop((first, second));
        generations.sort();
        let bad = &generations[damaged];
        let good = &generations[1 - damaged];
        let current = commit(root, "new").pin.snapshot_id.clone();
        let retained = BTreeSet::from([id.clone(), current]);
        let graph = |g: &str| {
            generation_dir(root, g)
                .unwrap()
                .join("graph/repository.arcana")
        };
        fs::write(graph(bad), b"broken").unwrap();
        assert!(pin(root, Some(bad)).is_err());
        assert_eq!(lookup_snapshot(root, &id).unwrap().generation(), good);
        assert_eq!(pin_snapshot(root, &id).unwrap().generation, *good);
        assert!(
            graph_deletions(root, &retained, &BTreeSet::from([bad.clone()]))
                .unwrap()
                .is_empty()
        );
        let protected = BTreeSet::new();
        let plan = graph_deletions(root, &retained, &protected).unwrap();
        assert_eq!(plan.as_slice(), std::slice::from_ref(bad));
        let guard = reclamation_guard(root).unwrap();
        assert_eq!(
            prune_graphs(root, &retained, &protected, &plan, &guard).unwrap(),
            1
        );
        drop(guard);
        assert!(
            graph_deletions(root, &retained, &protected)
                .unwrap()
                .is_empty()
        );
        assert_eq!(pin_snapshot(root, &id).unwrap().generation, *good);
        fs::write(graph(good), b"broken").unwrap();
        assert!(
            pin_snapshot(root, &id)
                .unwrap_err()
                .to_string()
                .contains(&id)
        );
        let err = graph_deletions(root, &retained, &BTreeSet::new()).unwrap_err();
        assert!(err.to_string().contains(&id));
        assert!(graph(good).exists());
    }
}
