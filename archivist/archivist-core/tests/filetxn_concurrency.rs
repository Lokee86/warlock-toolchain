use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use archivist_core::{
    ArchivistError, Config, FileUpdate, WriteMode, WriteOptions, apply_updates_with_options,
    recover_pending_txn, sha256_hex,
};

fn temp_dir(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("archivist-filetxn-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn concurrent_200_file_rewrite_is_fast_deterministic_and_cleans_wal() {
    let root = temp_dir("200files");
    let state = root.join(".warlock/archivist");
    let count = 200usize;

    // Seed 200 Markdown files across 10 subdirectories.
    let mut create_updates = Vec::with_capacity(count);
    for i in 0..count {
        let p = root.join(format!("docs/bucket-{}/doc-{i:03}.md", i % 10));
        create_updates.push(FileUpdate {
            path: p,
            old_text: None,
            new_text: format!("# Doc {i}\n\nInitial body {i}.\n"),
        });
    }

    let opts = WriteOptions::default();
    let t0 = Instant::now();
    let receipts = apply_updates_with_options(&root, &create_updates, &opts, Some(&state)).unwrap();
    let create_ms = t0.elapsed().as_millis();
    assert_eq!(receipts.len(), count);
    assert!(!state.join("txn/pending.json").exists());

    // Rewrite all 200 files concurrently.
    let mut rewrite_updates = Vec::with_capacity(count);
    for i in 0..count {
        let p = root.join(format!("docs/bucket-{}/doc-{i:03}.md", i % 10));
        rewrite_updates.push(FileUpdate {
            path: p,
            old_text: Some(format!("# Doc {i}\n\nInitial body {i}.\n")),
            new_text: format!("# Doc {i}\n\nUpdated body {i} with links.\n"),
        });
    }

    let t1 = Instant::now();
    let receipts2 =
        apply_updates_with_options(&root, &rewrite_updates, &opts, Some(&state)).unwrap();
    let rewrite_ms = t1.elapsed().as_millis();

    assert_eq!(receipts2.len(), count);
    assert!(!state.join("txn/pending.json").exists());
    for (i, receipt) in receipts2.iter().enumerate() {
        let expected_path = root.join(format!("docs/bucket-{}/doc-{i:03}.md", i % 10));
        assert_eq!(receipt.path, expected_path);
        let on_disk = fs::read_to_string(&expected_path).unwrap();
        assert_eq!(
            on_disk,
            format!("# Doc {i}\n\nUpdated body {i} with links.\n")
        );
        assert_eq!(receipt.after_sha256, sha256_hex(&on_disk));
    }
    eprintln!("200-file create: {create_ms}ms, 200-file rewrite: {rewrite_ms}ms");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn filters_noops_coalesces_duplicates_and_aborts_cleanly_on_conflict() {
    let root = temp_dir("coalesce");
    let a = root.join("docs/a.md");
    let b = root.join("docs/b.md");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(&a, "v1").unwrap();
    fs::write(&b, "same").unwrap();

    // Coalesce two updates to `a` and skip no-op update to `b`.
    let updates = vec![
        FileUpdate {
            path: a.clone(),
            old_text: Some("v1".into()),
            new_text: "v2".into(),
        },
        FileUpdate {
            path: b.clone(),
            old_text: Some("same".into()),
            new_text: "same".into(),
        },
        FileUpdate {
            path: a.clone(),
            old_text: Some("v2".into()),
            new_text: "v3".into(),
        },
    ];
    let receipts =
        apply_updates_with_options(&root, &updates, &WriteOptions::default(), None).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(fs::read_to_string(&a).unwrap(), "v3");

    // Conflict on `b` aborts Phase 1 before touching `a`.
    let bad_batch = vec![
        FileUpdate {
            path: a.clone(),
            old_text: Some("v3".into()),
            new_text: "v4".into(),
        },
        FileUpdate {
            path: b.clone(),
            old_text: Some("stale".into()),
            new_text: "new".into(),
        },
    ];
    let err = apply_updates_with_options(&root, &bad_batch, &WriteOptions::default(), None);
    assert!(matches!(err, Err(ArchivistError::Conflict(_))));
    assert_eq!(fs::read_to_string(&a).unwrap(), "v3");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn recovers_interrupted_transaction_from_pending_wal() {
    let root = temp_dir("wal");
    let state = root.join(".warlock/archivist");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(state.join("txn")).unwrap();

    let existing = root.join("docs/existing.md");
    let created = root.join("docs/created.md");
    fs::write(&existing, "corrupted half-write").unwrap();
    fs::write(&created, "partial new file").unwrap();

    let wal = serde_json::json!({
        "entries": [
            {
                "path": existing,
                "before_text": "clean original",
                "expected_after_sha256": sha256_hex("corrupted half-write")
            },
            {
                "path": created,
                "before_text": null,
                "expected_after_sha256": sha256_hex("partial new file")
            }
        ]
    });
    fs::write(
        state.join("txn/pending.json"),
        serde_json::to_vec(&wal).unwrap(),
    )
    .unwrap();

    let log = state.join("txn/pending.json");
    let saved = fs::read(&log).unwrap();
    let update = FileUpdate {
        path: root.join("docs/unrelated.md"),
        old_text: None,
        new_text: "unrelated".into(),
    };
    assert!(
        apply_updates_with_options(&root, &[update], &WriteOptions::default(), Some(&state))
            .is_err()
    );
    assert!(!root.join("docs/unrelated.md").exists());
    assert_eq!(fs::read(&log).unwrap(), saved);

    fs::write(&created, "external edit").unwrap();
    assert!(matches!(
        recover_pending_txn(&root, &state),
        Err(ArchivistError::Conflict(_))
    ));
    assert_eq!(
        fs::read_to_string(&existing).unwrap(),
        "corrupted half-write"
    );
    assert_eq!(fs::read_to_string(&created).unwrap(), "external edit");
    assert_eq!(fs::read(&log).unwrap(), saved);
    fs::write(&created, "partial new file").unwrap();
    let restored = recover_pending_txn(&root, &state).unwrap();
    assert_eq!(restored, 2);
    assert_eq!(fs::read_to_string(&existing).unwrap(), "clean original");
    assert!(!created.exists());
    assert!(!state.join("txn/pending.json").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parses_io_config_options() {
    let cfg = Config::parse(
        r#"
[io]
write_mode = "atomic"
max_concurrent_writes = 2
retry_attempts = 7
batch_yield_ms = 5
"#,
    )
    .unwrap();
    let opts = WriteOptions::from_io_config(&cfg.io);
    assert_eq!(opts.mode, WriteMode::Atomic);
    assert_eq!(opts.max_concurrent_writes, 2);
    assert_eq!(opts.retry_attempts, 7);
    assert_eq!(opts.batch_yield_ms, 5);
}

#[test]
fn inplace_mode_does_not_modify_hard_link_peers() {
    let root = temp_dir("hardlinks");
    let state = root.join(".warlock/archivist");
    let peer = root.join("peer.md");
    fs::write(&peer, "original").unwrap();
    let doc = root.join("doc.md");
    fs::hard_link(&peer, &doc).unwrap();
    let u = FileUpdate {
        path: doc.clone(),
        old_text: Some("original".into()),
        new_text: "changed".into(),
    };
    let options = WriteOptions {
        mode: WriteMode::InPlace,
        retry_attempts: usize::MAX,
        max_concurrent_writes: usize::MAX,
        ..Default::default()
    };
    apply_updates_with_options(&root, &[u], &options, Some(&state)).unwrap();
    assert_eq!(fs::read_to_string(&doc).unwrap(), "changed");
    assert_eq!(fs::read_to_string(&peer).unwrap(), "original");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn recovery_rejects_unrecognized_ledger_and_recreated_source_before_any_rollback() {
    let root = temp_dir("recovery-conflicts");
    let state = root.join(".archivist");
    let docs = root.join("docs");
    let ledger = state.join("review/ledger.json");
    let log = state.join("txn/pending.json");
    let src = docs.join("old.md");
    let dst = docs.join("new.md");
    fs::create_dir_all(&docs).unwrap();
    fs::create_dir_all(ledger.parent().unwrap()).unwrap();
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&dst, "moved").unwrap();
    let pending = serde_json::json!({
        "entries": [
            {"path":src, "before_text":"original", "expected_after_sha256":null},
            {"path":dst, "before_text":null, "expected_after_sha256":sha256_hex("moved")}
        ],
        "ledger": {"before_sha256":sha256_hex("old"),"after_sha256":sha256_hex("new")}
    });
    fs::write(&log, pending.to_string()).unwrap();
    fs::write(&ledger, "different history").unwrap();
    assert!(matches!(
        recover_pending_txn(&docs, &state),
        Err(ArchivistError::Conflict(_))
    ));
    assert!(!src.exists());
    assert_eq!(fs::read_to_string(&dst).unwrap(), "moved");
    fs::write(&ledger, "old").unwrap();
    fs::write(&src, "external edit").unwrap();
    assert!(matches!(
        recover_pending_txn(&docs, &state),
        Err(ArchivistError::Conflict(_))
    ));
    assert_eq!(fs::read_to_string(&src).unwrap(), "external edit");
    assert_eq!(fs::read_to_string(&dst).unwrap(), "moved");
    assert!(log.is_file());

    // Restart after one original file has already been restored.
    fs::write(&src, "original").unwrap();
    assert_eq!(recover_pending_txn(&docs, &state).unwrap(), 1);
    assert_eq!(fs::read_to_string(&src).unwrap(), "original");
    assert!(!dst.exists());
    assert!(!log.exists());
    fs::remove_dir_all(root).unwrap();
}
