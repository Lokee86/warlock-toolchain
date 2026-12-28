#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arcana::managed::{
    Arcana, CONSUMER_STATE_VERSION, ConsumerDefinition, ConsumerSuccessState,
    add_consumer_definition, run_consumer, run_consumers, state_root, timeout_for,
    validate_consumer_name,
};
use arcana_index::AdapterHost;

use support::TestDirectory;
use support::scan_adapter::{FixtureAdapter, write};

fn initialized(repo: &std::path::Path) -> (std::path::PathBuf, arcana::managed::ScanReport) {
    write(repo, "main.py", "value = 1\n");
    let (handle, report) =
        Arcana::initialize_with_host(repo, AdapterHost::new(repo.join("adapters"))).unwrap();
    (handle.state_root().to_path_buf(), report)
}

#[test]
fn runs_all_consumers_in_order_aggregates_failures_and_persists_successes() {
    let root = TestDirectory::new("consumer-run-all");
    let repository = root.path.join("repository");
    let (state, report) = initialized(&repository);
    let snapshot = report.snapshot_id.as_str();

    add(&state, "01-failing.json", "helper_fail", 0);
    add(&state, "02-success.json", "helper_success_02", 0);
    add(&state, "03-success.json", "helper_success_03", 0);

    let mut output = Vec::new();
    let error = run_consumers(&repository, &state, snapshot, Some(&mut output)).unwrap_err();
    assert!(error.to_string().contains("01-failing.json"));

    let order = fs::read_to_string(repository.join("consumer-order")).unwrap();
    assert_eq!(order, "fail\nsuccess-02\nsuccess-03\n");
    assert!(
        String::from_utf8(output)
            .unwrap()
            .contains("helper-output-success-02")
    );

    for name in ["02-success.json", "03-success.json"] {
        let data = fs::read(state.join("consumer-state").join(name)).unwrap();
        let success: ConsumerSuccessState = serde_json::from_slice(&data).unwrap();
        assert_eq!(success.version, CONSUMER_STATE_VERSION);
        assert_eq!(success.snapshot_id, snapshot);
        assert_eq!(success.generation, report.generation);
        assert!(arcana_index::validate_sha256_id(&success.delivery_id).is_ok());
        assert_eq!(
            String::from_utf8(data).unwrap(),
            format!("{}\n", serde_json::to_string_pretty(&success).unwrap())
        );
    }
    assert!(!state.join("consumer-state/01-failing.json").exists());
}

#[test]
fn consumer_receives_repository_state_snapshot_and_working_directory() {
    let root = TestDirectory::new("consumer-environment");
    let repository = root.path.join("repository");
    let (state, report) = initialized(&repository);
    let snapshot = report.snapshot_id.as_str();
    add(&state, "env.json", "helper_environment", 0);

    run_consumer(&repository, &state, "env.json", snapshot, None).unwrap();

    let value = fs::read_to_string(repository.join("consumer-environment")).unwrap();
    let lines = value.lines().collect::<Vec<_>>();
    assert_eq!(lines[0], repository.to_string_lossy());
    assert_eq!(lines[1], state.to_string_lossy());
    assert_eq!(lines[2], snapshot);
    assert_eq!(lines[4], report.generation);
    let saved: ConsumerSuccessState =
        serde_json::from_slice(&fs::read(state.join("consumer-state/env.json")).unwrap()).unwrap();
    assert_eq!(lines[5], saved.delivery_id);
    assert_eq!(
        std::path::PathBuf::from(lines[3]).canonicalize().unwrap(),
        repository.canonicalize().unwrap()
    );
}

#[cfg(unix)]
#[test]
fn linked_definition_and_publication_pointer_are_refused_before_side_effects() {
    let root = TestDirectory::new("consumer-link");
    let repo = root.path.join("repo");
    let (state, report) = initialized(&repo);
    let snapshot = report.snapshot_id.as_str();
    add(&state, "original.json", "helper_scan", 0);
    std::os::unix::fs::symlink("original.json", state.join("consumers/linked.json")).unwrap();
    let error = run_consumer(&repo, &state, "linked.json", snapshot, None).unwrap_err();
    assert!(error.to_string().contains("symlink"));
    assert!(!repo.join("scan-consumer").exists());
    fs::create_dir(state.join("consumer-state")).unwrap();
    std::os::unix::fs::symlink("../old-pin", state.join("consumer-state/original.json")).unwrap();
    assert!(run_consumer(&repo, &state, "original.json", snapshot, None).is_err());
    assert!(!repo.join("scan-consumer").exists());
    assert!(arcana::managed::remove_consumer_definition(&state, "original.json").is_err());
    assert!(state.join("consumers/original.json").is_file());
    let state = root.path.join("linked");
    fs::create_dir(&state).unwrap();
    std::os::unix::fs::symlink("../other", state.join("snapshots")).unwrap();
    assert!(arcana::managed::Store::new(&state).lock().is_err());
    assert!(!state.join("LOCK").exists());
    fs::remove_file(state.join("snapshots")).unwrap();
    fs::write(state.join("old-current"), snapshot).unwrap();
    std::os::unix::fs::symlink("old-current", state.join("CURRENT")).unwrap();
    assert!(arcana::managed::Store::new(&state).lock().is_err());
    assert!(!state.join("LOCK").exists());
    assert_eq!(
        fs::read_to_string(state.join("old-current")).unwrap(),
        snapshot
    );
}

#[cfg(windows)]
#[test]
fn consumer_rejects_alternate_stream_names_before_creating_state() {
    assert!(validate_consumer_name("victim.json:stream.json").is_err());
}

#[test]
fn timeout_is_bounded_and_does_not_persist_success_state() {
    let root = TestDirectory::new("consumer-timeout");
    let repository = root.path.join("repository");
    let (state, report) = initialized(&repository);
    let snapshot = report.snapshot_id.as_str();
    add(&state, "slow.json", "helper_sleep", 10_000_000);

    let definition =
        arcana::managed::load_consumer_definition(&state.join("consumers/slow.json")).unwrap();
    assert_eq!(timeout_for(&definition), Duration::from_millis(10));

    let error = run_consumer(&repository, &state, "slow.json", snapshot, None).unwrap_err();
    assert!(error.to_string().contains("context deadline exceeded"));
    assert!(!state.join("consumer-state/slow.json").exists());
}

fn execution_definition(helper: &str, timeout: Duration) -> ConsumerDefinition {
    ConsumerDefinition {
        version: 1,
        command: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        args: vec!["--exact".into(), helper.into(), "--nocapture".into()],
        timeout_nanos: timeout.as_nanos().try_into().unwrap(),
    }
}

fn running_marker(name: &str) -> fs::File {
    let lock = fs::File::create(format!("{name}.lock")).unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();
    fs::write(format!("{name}.started"), "ready").unwrap();
    lock
}

#[test]
fn helper_blocking_tree() {
    if !consumer_child() {
        return;
    }
    let _lock = running_marker("direct");
    let mut descendant = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "helper_blocking_descendant", "--nocapture"])
        .spawn()
        .unwrap();
    descendant.wait().unwrap();
}

#[test]
fn helper_blocking_descendant() {
    if !consumer_child() {
        return;
    }
    let _lock = running_marker("descendant");
    std::thread::sleep(Duration::from_secs(30));
}

fn assert_tree_stopped(repository: &std::path::Path) {
    let deadline = Instant::now() + Duration::from_secs(3);
    for name in ["direct", "descendant"] {
        assert!(repository.join(format!("{name}.started")).is_file());
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(repository.join(format!("{name}.lock")))
            .unwrap();
        loop {
            match fs2::FileExt::try_lock_exclusive(&lock) {
                Ok(()) => break,
                Err(error)
                    if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() =>
                {
                    assert!(
                        Instant::now() < deadline,
                        "{name} process still holds its lock"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(error) => panic!("checking {name} process lock: {error}"),
            }
        }
    }
}

fn interrupted_tree(cancel: bool) {
    let root = TestDirectory::new("consumer-interrupted-tree");
    let repository = root.path.join("repository");
    let (state, report) = initialized(&repository);
    let pin =
        arcana::publication::pin_repository(&repository, &state, Some(&report.generation)).unwrap();
    let definition = execution_definition("helper_blocking_tree", Duration::from_secs(8));
    let cancelled = || cancel && repository.join("descendant.started").exists();
    let start = Instant::now();
    let error = arcana::managed::consumer::run_definition_pinned_with_cancel(
        &repository,
        &pin,
        "tree.json",
        &definition,
        None,
        &cancelled,
    )
    .unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(15), "{error}");
    let message = error.to_string();
    assert!(
        message.contains(if cancel {
            "cancelled"
        } else {
            "context deadline exceeded"
        }),
        "{message}"
    );
    assert_tree_stopped(&repository);
    assert!(!state.join("consumer-state/tree.json").exists());
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn timeout_stops_direct_and_descendant_consumers_without_success() {
    interrupted_tree(false);
}

#[test]
fn cancellation_stops_direct_and_descendant_consumers_without_success() {
    interrupted_tree(true);
}

fn noisy_consumer(exit: i32) {
    if !consumer_child() {
        return;
    }
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(b"noise-start\n").unwrap();
    stdout.write_all(&vec![b'x'; 256 * 1024]).unwrap();
    stdout.write_all(b"\nnoise-end\n").unwrap();
    stdout.flush().unwrap();
    std::process::exit(exit);
}

#[test]
fn helper_noisy_success() {
    noisy_consumer(0);
}

#[test]
fn helper_noisy_failure() {
    noisy_consumer(7);
}

#[test]
fn noisy_consumers_have_bounded_diagnostics_without_changing_success() {
    let root = TestDirectory::new("consumer-noisy");
    let repository = root.path.join("repository");
    let (state, report) = initialized(&repository);
    let pin =
        arcana::publication::pin_repository(&repository, &state, Some(&report.generation)).unwrap();
    let mut output = Vec::new();
    let success = execution_definition("helper_noisy_success", Duration::from_secs(10));
    arcana::managed::consumer::run_definition_pinned_with_cancel(
        &repository,
        &pin,
        "noisy.json",
        &success,
        Some(&mut output),
        &|| false,
    )
    .unwrap();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("truncated") && output.len() <= 64 * 1024 + 512);
    assert!(state.join("consumer-state/noisy.json").is_file());

    let failure = execution_definition("helper_noisy_failure", Duration::from_secs(10));
    let error = arcana::managed::consumer::run_definition_pinned_with_cancel(
        &repository,
        &pin,
        "failed.json",
        &failure,
        None,
        &|| false,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("truncated") && error.len() <= 64 * 1024 + 1024);
    assert!(!state.join("consumer-state/failed.json").exists());
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn validates_names_and_registry_json_compatibility() {
    let root = TestDirectory::new("consumer-registry");
    let state = root.path.join("state/v2");
    let definition = ConsumerDefinition {
        version: 1,
        command: "arcana".into(),
        args: vec!["status".into()],
        timeout_nanos: 1_500_000,
    };
    add_consumer_definition(&state, "inspect.json", &definition).unwrap();
    assert_eq!(
        fs::read_to_string(state.join("consumers/inspect.json")).unwrap(),
        "{\n  \"version\": 1,\n  \"command\": \"arcana\",\n  \"args\": [\n    \"status\"\n  ],\n  \"timeout\": \"1.5ms\"\n}\n"
    );

    for name in [
        "arcana.json",
        "ARCANA.json",
        "",
        "alpha",
        "../alpha.json",
        r"nested\alpha.json",
        "alpha.txt",
        ".json",
    ] {
        assert!(validate_consumer_name(name).is_err(), "accepted {name:?}");
    }
}

#[test]
fn an_old_consumer_is_inert_until_registered_in_the_new_store() {
    let root = TestDirectory::new("competing-consumers");
    let repo = root.path.join("repository");
    let adapters = root.path.join("adapters");
    write(&repo, "a.py", "value = 1\n");
    write(&adapters, "python/adapter.py", "version = 1\n");
    let host = || {
        let mut host = AdapterHost::new(&adapters);
        host.register("python", Arc::new(FixtureAdapter::new(false)));
        host
    };
    let legacy = repo.join(".lexicon");
    let preferred = state_root(&repo);
    add(&legacy, "scan.json", "helper_scan", 0);
    Arcana::initialize_with_host(&repo, host()).unwrap();
    write(&repo, "a.py", "value = 2\n");
    let opened = Arcana::open_with_host(&repo, host()).unwrap();
    opened.scan().unwrap();
    assert!(!repo.join("scan-consumer").exists());
    add(&preferred, "scan.json", "helper_scan", 0);
    write(&repo, "a.py", "value = 3\n");
    opened.scan().unwrap();
    assert!(repo.join("scan-consumer").exists());
}

#[test]
fn public_scan_notifies_consumers_but_initialize_does_not() {
    let root = TestDirectory::new("consumer-scan-hook");
    let repository = root.path.join("repository");
    let adapter_root = root.path.join("adapters");
    write(&repository, "a.py", "value = 1\n");
    write(&adapter_root, "python/adapter.py", "version = 1\n");

    let state = state_root(&repository);
    add(&state, "scan.json", "helper_scan", 0);

    let adapter = Arc::new(FixtureAdapter::new(false));
    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter);

    let (lexicon, initialized) = Arcana::initialize_with_host(&repository, host).unwrap();
    assert!(!repository.join("scan-consumer").exists());
    assert!(!state.join("consumer-state/scan.json").exists());

    let report = lexicon.scan().unwrap();
    assert_eq!(report.snapshot_id, initialized.snapshot_id);
    assert!(!repository.join("scan-consumer").exists());
    write(&repository, "a.py", "value = 2\n");
    let report = lexicon.scan().unwrap();
    assert_ne!(report.generation, initialized.generation);
    assert_eq!(
        fs::read_to_string(repository.join("scan-consumer")).unwrap(),
        report.snapshot_id
    );
    let success: ConsumerSuccessState =
        serde_json::from_slice(&fs::read(state.join("consumer-state/scan.json")).unwrap()).unwrap();
    assert_eq!(success.snapshot_id, report.snapshot_id);
}

fn add(state_root: &std::path::Path, name: &str, helper: &str, timeout_nanos: u64) {
    add_consumer_definition(
        state_root,
        name,
        &ConsumerDefinition {
            version: 1,
            command: std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            args: vec!["--exact".into(), helper.into(), "--nocapture".into()],
            timeout_nanos,
        },
    )
    .unwrap();
}

#[test]
fn helper_fail() {
    if !consumer_child() {
        return;
    }
    append_order("fail");
    std::process::exit(3);
}

#[test]
fn helper_success_02() {
    if !consumer_child() {
        return;
    }
    append_order("success-02");
    std::io::stdout()
        .write_all(b"helper-output-success-02")
        .unwrap();
    std::process::exit(0);
}

#[test]
fn helper_success_03() {
    if !consumer_child() {
        return;
    }
    append_order("success-03");
    std::process::exit(0);
}

#[test]
fn helper_environment() {
    if !consumer_child() {
        return;
    }
    let repository = std::env::var("ARCANA_REPOSITORY").unwrap();
    let state = std::env::var("ARCANA_STATE_ROOT").unwrap();
    let snapshot = std::env::var("ARCANA_SNAPSHOT_ID").unwrap();
    let cwd = std::env::current_dir().unwrap();
    let generation = std::env::var("ARCANA_GENERATION").unwrap();
    let delivery = std::env::var("ARCANA_DELIVERY_ID").unwrap();
    fs::write(
        std::path::Path::new(&repository).join("consumer-environment"),
        format!(
            "{repository}\n{state}\n{snapshot}\n{}\n{generation}\n{delivery}\n",
            cwd.display()
        ),
    )
    .unwrap();
    std::process::exit(0);
}

#[test]
fn helper_sleep() {
    if !consumer_child() {
        return;
    }
    std::thread::sleep(Duration::from_millis(200));
    std::process::exit(0);
}

#[test]
fn helper_scan() {
    if !consumer_child() {
        return;
    }
    let repository = std::env::var("ARCANA_REPOSITORY").unwrap();
    let snapshot = std::env::var("ARCANA_SNAPSHOT_ID").unwrap();
    fs::write(
        std::path::Path::new(&repository).join("scan-consumer"),
        snapshot,
    )
    .unwrap();
    std::process::exit(0);
}

fn consumer_child() -> bool {
    std::env::var_os("ARCANA_REPOSITORY").is_some()
        && std::env::var_os("ARCANA_STATE_ROOT").is_some()
        && std::env::var_os("ARCANA_SNAPSHOT_ID").is_some()
}

fn append_order(value: &str) {
    let repository = std::env::var("ARCANA_REPOSITORY").unwrap();
    let path = std::path::Path::new(&repository).join("consumer-order");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{value}").unwrap();
}

#[test]
fn failed_delivery_keeps_its_generation_until_a_stable_id_replay_succeeds() {
    let root = TestDirectory::new("consumer-replay");
    let repo = root.path.join("repo");
    let (state, _) = initialized(&repo);
    let handle = Arcana::open(&repo).unwrap();
    add(&state, "replay.json", "helper_fail_once", 0);
    write(&repo, "main.py", "value = 2\n");
    let err = handle.scan().unwrap_err();
    let failed = err.publication().expect("pair committed before delivery");
    let delivery = fs::read_to_string(repo.join("first-delivery")).unwrap();
    assert_eq!(handle.store().current().unwrap().0, failed.snapshot_id);
    write(&repo, "main.py", "value = 3\n");
    let newer = handle.scan().unwrap();
    assert_ne!(newer.generation, failed.generation);
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        1
    );
    let plan = handle
        .store()
        .plan_gc(arcana::managed::GcOptions::default())
        .unwrap();
    assert!(!plan.delete_generations.contains(&failed.generation));
    handle.store().execute_gc(plan, false).unwrap();
    let pin = arcana::publication::pin_repository(&repo, &state, Some(&failed.generation)).unwrap();
    arcana::managed::consumer::run_consumer_pinned(&repo, &pin, "replay.json", None).unwrap();
    let receipt: ConsumerSuccessState =
        serde_json::from_slice(&fs::read(state.join("consumer-state/replay.json")).unwrap())
            .unwrap();
    assert_eq!(receipt.delivery_id, delivery);
    assert_eq!(receipt.generation, failed.generation);
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(handle.store().current().unwrap().0, newer.snapshot_id);
}

#[test]
fn busy_consumer_keeps_the_new_generation_available_for_retry() {
    let root = TestDirectory::new("busy-consumer-retention");
    let repo = root.path.join("repo");
    let (state, _) = initialized(&repo);
    let handle = Arcana::open(&repo).unwrap();
    let name = "busy.json";
    add(&state, name, "helper_success_02", 0);
    let guard = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(state.join("consumer-locks").join(name))
        .unwrap();
    fs2::FileExt::lock_exclusive(&guard).unwrap();

    write(&repo, "main.py", "value = 2\n");
    let error = handle.scan().unwrap_err();
    assert!(error.to_string().contains("is busy"), "{error}");
    let busy = error.publication().expect("pair committed before delivery");
    drop(guard);
    write(&repo, "main.py", "value = 3\n");
    let current = handle.scan().unwrap();
    assert_ne!(busy.generation, current.generation);

    let plan = handle
        .store()
        .plan_gc(arcana::managed::GcOptions::default())
        .unwrap();
    assert!(!plan.delete_generations.contains(&busy.generation));
    handle.store().execute_gc(plan, false).unwrap();
    run_consumer(&repo, &state, name, &busy.snapshot_id, None).unwrap();
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn consumer_cannot_refresh_the_same_store_through_an_equivalent_path() {
    let root = TestDirectory::new("consumer-recursive-alias");
    let repo = root.path.join("repo");
    let (state, initial) = initialized(&repo);
    let state_alias = state.join("generations").join("..");
    write(&repo, "main.py", "value = 2\n");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_arcana"))
        .args(["scan", "--repo"])
        .arg(&repo)
        .arg("--state")
        .arg(state.parent().unwrap())
        .env("ARCANA_DELIVERY_ID", "test-delivery")
        .env("ARCANA_STATE_ROOT", state_alias)
        .output()
        .unwrap();
    assert!(!result.status.success());
    let message = String::from_utf8_lossy(&result.stderr);
    assert!(message.contains("cannot recursively refresh"), "{message}");
    assert_eq!(
        arcana::publication::pin_repository(&repo, &state, None)
            .unwrap()
            .generation,
        initial.generation
    );
}

#[test]
fn helper_fail_once() {
    if !consumer_child() {
        return;
    }
    let repo = std::path::PathBuf::from(std::env::var_os("ARCANA_REPOSITORY").unwrap());
    let path = repo.join("first-delivery");
    if !path.exists() {
        fs::write(path, std::env::var("ARCANA_DELIVERY_ID").unwrap()).unwrap();
        std::process::exit(3);
    }
    std::process::exit(0);
}
