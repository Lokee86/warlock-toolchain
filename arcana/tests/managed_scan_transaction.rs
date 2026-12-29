#[path = "../index/tests/support/mod.rs"]
mod support;

use arcana::managed::{Arcana, ScanOutcome};
use arcana_index::AdapterHost;
use arcana_index::{
    LanguageEntry, LanguageResult, SnapshotManifest, StorageError, assemble_manifest,
};

use support::TestDirectory;

#[test]
fn manifest_assembly_is_deterministic_and_supports_removal() {
    let manifest = SnapshotManifest {
        version: 1,
        state_commit: "old".into(),
        languages: Some(vec![language("python", "old"), language("ruby", "old")]),
    };
    let assembled = assemble_manifest(
        manifest,
        vec![
            LanguageResult {
                language: "ruby".into(),
                entry: None,
            },
            LanguageResult {
                language: "python".into(),
                entry: Some(language("python", "new")),
            },
            LanguageResult {
                language: "rust".into(),
                entry: Some(language("rust", "new")),
            },
        ],
    )
    .unwrap();

    let languages = assembled.languages.unwrap();
    assert_eq!(
        languages
            .iter()
            .map(|entry| entry.language.as_str())
            .collect::<Vec<_>>(),
        vec!["python", "rust"]
    );
    assert_eq!(languages[0].adapter_version, "new");
}

#[test]
fn manifest_assembly_rejects_mismatched_result_language() {
    let error = assemble_manifest(
        SnapshotManifest {
            version: 1,
            state_commit: "old".into(),
            languages: Some(Vec::new()),
        },
        vec![LanguageResult {
            language: "python".into(),
            entry: Some(language("ruby", "test")),
        }],
    )
    .unwrap_err();
    assert!(matches!(error, StorageError::Materialization(_)));
}

#[test]
fn cancelled_scan_keeps_the_prior_pair_and_next_scan_collects_the_edit() {
    let dir = TestDirectory::new("scan-cancellation");
    let repo = dir.path.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("main.py"), "value = 1\n").unwrap();
    let (handle, initial) =
        Arcana::initialize_with_host(&repo, AdapterHost::new(dir.path.join("adapters"))).unwrap();
    let old = handle.store().pin("CURRENT").unwrap();
    std::fs::write(repo.join("main.py"), "value = 2\n").unwrap();
    let result = handle.scan_with_cancel(&|| true).unwrap();
    assert!(matches!(result, ScanOutcome::Cancelled { recovered: None }));
    assert_eq!(handle.store().current().unwrap().0, initial.snapshot_id);
    let next = handle.scan().unwrap();
    assert_ne!(next.snapshot_id, initial.snapshot_id);
    assert_ne!(next.generation, initial.generation);
    assert_eq!(next.changed.len(), 1);
    assert_eq!(old.current().unwrap().0, initial.snapshot_id);
    assert_eq!(old.pin.generation, initial.generation);
    assert_eq!(handle.store().current().unwrap().0, next.snapshot_id);
}

fn language(language: &str, adapter_version: &str) -> LanguageEntry {
    LanguageEntry {
        language: language.into(),
        adapter_version: adapter_version.into(),
        adapter_fingerprint: String::new(),
        schema_version: 1,
        repository: "repo".into(),
        analysis_config_id: "config".into(),
        shared_object_id: String::new(),
        dependency_index_id: String::new(),
        files: Some(Vec::new()),
    }
}

#[test]
fn cancelled_initialization_can_be_retried_with_fresh_configuration() {
    let dir = TestDirectory::new("init-cancellation");
    let repo = dir.path.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("main.py"), "value = 1\n").unwrap();
    let state = arcana::managed::state_root(&repo);
    let attempts = std::cell::Cell::new(0);
    let result = Arcana::initialize_at_with_cancel(
        &repo,
        &state,
        AdapterHost::new(dir.path.join("adapters")),
        None,
        false,
        &|| {
            attempts.set(attempts.get() + 1);
            attempts.get() > 1
        },
    )
    .unwrap();
    assert!(result.is_none());
    assert!(!state.join("CURRENT").exists());
    assert!(!state.join("config.json").exists());
    let (_, report) = Arcana::initialize_at(
        &repo,
        &state,
        AdapterHost::new(dir.path.join("fresh-adapters")),
        None,
    )
    .unwrap();
    assert!(!report.generation.is_empty());
}

#[test]
fn cancelled_initialization_reports_failed_recovery_and_preserves_ownership() {
    let dir = TestDirectory::new("init-cancellation-cleanup");
    let repo = dir.path.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("main.py"), "value = 1\n").unwrap();
    let state = arcana::managed::state_root(&repo);
    let pending = state.join("PENDING");
    let result = Arcana::initialize_at_with_cancel(
        &repo,
        &state,
        AdapterHost::new(dir.path.join("adapters")),
        None,
        false,
        &|| {
            if !pending.exists() {
                return false;
            }
            std::fs::write(&pending, b"damaged during cancellation").unwrap();
            true
        },
    );
    let error = result
        .err()
        .expect("recovery failure must reach the caller");
    assert!(
        error.to_string().contains("Arcana recovery needed"),
        "{error}"
    );
    assert!(!state.join("CURRENT").exists());
    assert!(state.join("config.json").is_file());
    assert_eq!(
        std::fs::read(&pending).unwrap(),
        b"damaged during cancellation"
    );
}

#[test]
fn reviewed_delivery_replaces_registry_with_pin_and_unlocked_writer() {
    let dir = TestDirectory::new("scan-delivery");
    let repo = dir.path.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("main.py"), "value = 1\n").unwrap();
    let (handle, _) =
        Arcana::initialize_with_host(&repo, AdapterHost::new(dir.path.join("adapters"))).unwrap();
    let consumers = handle.state_root().join("consumers");
    std::fs::create_dir_all(&consumers).unwrap();
    std::fs::write(consumers.join("unapproved.json"), "invalid registry entry").unwrap();
    std::fs::write(repo.join("main.py"), "value = 2\n").unwrap();
    let mut delivered = None;
    let result = handle
        .scan_with_delivery(None, None, &|| false, &mut |pin| {
            let _writer = handle.store().lock().unwrap();
            assert_eq!(pin.root(), handle.state_root());
            delivered = Some((pin.snapshot_id.clone(), pin.generation.clone()));
            vec!["approved action reported an error".to_owned()]
        })
        .unwrap();
    let ScanOutcome::Completed(report) = result else {
        panic!("unexpected cancellation")
    };
    assert_eq!(delivered.unwrap(), (report.snapshot_id, report.generation));
    assert_eq!(
        report.warnings.last().unwrap(),
        "approved action reported an error"
    );
    handle
        .scan_with_delivery(None, None, &|| false, &mut |_| panic!("no-op delivery"))
        .unwrap();
}
