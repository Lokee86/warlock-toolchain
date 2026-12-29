#[path = "../index/tests/support/mod.rs"]
mod support;

use std::{fs, sync::Arc};

use arcana::managed::{
    Arcana, ConsumerDefinition, ConsumerSuccessState, ScanOutcome, add_consumer_definition,
    consumer::{
        RegisteredDelivery, run_consumer_pinned, run_registered_definition_pinned_with_cancel,
    },
    remove_consumer_definition,
};
use arcana_index::AdapterHost;
use support::{
    TestDirectory,
    scan_adapter::{FixtureAdapter, write},
};

fn fixture(repo: &std::path::Path) -> (Arcana, ConsumerDefinition) {
    write(repo, "main.py", "value = 1\n");
    let mut host = AdapterHost::new(repo.join("adapters"));
    host.register("python", Arc::new(FixtureAdapter::new(false)));
    let (arcana, _) =
        Arcana::initialize_with_host_and_languages(repo, host, &["python".into()]).unwrap();
    let definition = ConsumerDefinition {
        version: 1,
        command: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        args: vec![
            "--exact".into(),
            "helper_delivery".into(),
            "--nocapture".into(),
        ],
        timeout_nanos: 0,
    };
    add_consumer_definition(arcana.state_root(), "hook.json", &definition).unwrap();
    (arcana, definition)
}

#[test]
fn helper_delivery() {
    if let Some(generation) = std::env::var_os("ARCANA_GENERATION") {
        fs::write("delivered", generation.to_string_lossy().as_bytes()).unwrap();
    }
}

#[test]
fn committed_intent_survives_callback_exit_noop_and_gc_until_exact_replay() {
    let root = TestDirectory::new("consumer-outbox");
    let repo = root.path.join("repo");
    let (arcana, definition) = fixture(&repo);
    let state = arcana.state_root();
    write(&repo, "main.py", "value = 2\n");
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = arcana.scan_with_delivery(None, None, &|| false, &mut |_| {
            panic!("delivery interrupted")
        });
    }));
    assert!(interrupted.is_err());
    let first = arcana::publication::pin_repository(&repo, state, None).unwrap();
    let generation = first.generation.clone();
    let snapshot = first.snapshot_id.clone();
    drop(first);
    let pending = state.join("consumer-pending");
    let receipt_path = fs::read_dir(&pending)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let receipt: ConsumerSuccessState =
        serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
    assert_eq!(receipt.generation, generation);
    assert_eq!(receipt.snapshot_id, snapshot);
    assert!(!repo.join("delivered").exists());

    let mut deliveries = 0;
    let noop = arcana
        .scan_with_delivery(None, None, &|| false, &mut |_| {
            deliveries += 1;
            vec![]
        })
        .unwrap();
    assert!(matches!(noop, ScanOutcome::Completed(ref report) if report.mode == "existing"));
    assert_eq!(deliveries, 0);
    assert!(receipt_path.exists());

    write(&repo, "main.py", "value = 3\n");
    arcana
        .scan_with_delivery(None, None, &|| false, &mut |_| vec![])
        .unwrap();
    let plan = arcana.store().plan_gc(1).unwrap();
    assert!(!plan.delete_generations.contains(&generation));
    arcana.store().execute_gc(plan, false).unwrap();
    let pin = arcana::publication::pin_repository(&repo, state, Some(&generation)).unwrap();
    let mut changed = definition.clone();
    changed.args.push("changed".into());
    add_consumer_definition(state, "hook.json", &changed).unwrap();
    let error = run_consumer_pinned(&repo, &pin, "hook.json", None).unwrap_err();
    assert!(
        error.to_string().contains("different registration"),
        "{error}"
    );
    assert!(receipt_path.exists());
    assert!(!repo.join("delivered").exists());
    add_consumer_definition(state, "hook.json", &definition).unwrap();
    run_consumer_pinned(&repo, &pin, "hook.json", None).unwrap();
    assert_eq!(
        fs::read_to_string(repo.join("delivered")).unwrap(),
        generation
    );
    assert!(!receipt_path.exists());
    drop(pin);
    remove_consumer_definition(state, "hook.json").unwrap();
    assert_eq!(fs::read_dir(pending).unwrap().count(), 0);
}

#[test]
fn delayed_automatic_delivery_cannot_replace_a_newer_success() {
    let root = TestDirectory::new("consumer-outbox-order");
    let repo = root.path.join("repo");
    let (arcana, definition) = fixture(&repo);
    let state = arcana.state_root();
    write(&repo, "main.py", "value = 2\n");
    arcana
        .scan_with_delivery(None, None, &|| false, &mut |_| vec![])
        .unwrap();
    let first = arcana::publication::pin_repository(&repo, state, None).unwrap();

    write(&repo, "main.py", "value = 3\n");
    let newer = arcana.scan().unwrap();
    let result = run_registered_definition_pinned_with_cancel(
        &repo,
        &first,
        "hook.json",
        &definition,
        RegisteredDelivery::Automatic,
        &|| false,
    );
    assert_eq!(
        fs::read_to_string(repo.join("delivered")).unwrap(),
        newer.generation
    );
    assert!(result.unwrap_err().to_string().contains("superseded"));
    let success = fs::read(state.join("consumer-state/hook.json")).unwrap();
    let receipt: ConsumerSuccessState = serde_json::from_slice(&success).unwrap();
    assert_eq!(receipt.generation, newer.generation);
    run_consumer_pinned(&repo, &first, "hook.json", None).unwrap();
    assert_eq!(
        fs::read_to_string(repo.join("delivered")).unwrap(),
        first.generation
    );
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn cancellation_after_head_commit_reports_deferred_intent() {
    let root = TestDirectory::new("consumer-outbox-cancel");
    let repo = root.path.join("repo");
    let (arcana, _) = fixture(&repo);
    let state = arcana.state_root();
    let previous = fs::read_to_string(state.join("CURRENT")).unwrap();
    write(&repo, "main.py", "value = 2\n");
    let cancelled = || fs::read_to_string(state.join("CURRENT")).is_ok_and(|head| head != previous);
    let outcome = arcana.scan_with_cancel(&cancelled).unwrap();
    let ScanOutcome::Completed(report) = outcome else {
        panic!("committed scan must be reported")
    };
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains("Cancellation arrived after publication"))
    );
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        1
    );
    assert!(!repo.join("delivered").exists());
}

#[test]
fn approved_automatic_delivery_skips_new_registration_but_explicit_retry_runs() {
    let root = TestDirectory::new("consumer-outbox-late");
    let repo = root.path.join("repo");
    let (arcana, definition) = fixture(&repo);
    let state = arcana.state_root();
    write(&repo, "main.py", "value = 2\n");
    arcana
        .scan_with_delivery(None, None, &|| false, &mut |pin| {
            add_consumer_definition(state, "late.json", &definition).unwrap();
            run_registered_definition_pinned_with_cancel(
                &repo,
                pin,
                "late.json",
                &definition,
                RegisteredDelivery::Automatic,
                &|| false,
            )
            .unwrap();
            assert!(!repo.join("delivered").exists());
            let mut output = Vec::new();
            run_registered_definition_pinned_with_cancel(
                &repo,
                pin,
                "late.json",
                &definition,
                RegisteredDelivery::Explicit(&mut output),
                &|| false,
            )
            .unwrap();
            assert_eq!(
                fs::read_to_string(repo.join("delivered")).unwrap(),
                pin.generation
            );
            vec![]
        })
        .unwrap();
}
