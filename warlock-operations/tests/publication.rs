use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use warlock_operations::{Configuration, Workspace};

struct Checkout {
    dir: tempfile::TempDir,
    ws: Arc<Workspace>,
    before: Value,
}

impl Checkout {
    fn changed() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let bundle = dir.path().join("bundle");
        fs::create_dir(&repo).unwrap();
        fs::create_dir_all(bundle.join("adapters")).unwrap();
        let source = repo.join("worker.py");
        fs::write(&source, "def old_name():\n    return 1\n").unwrap();
        let presets = dir.path().join("presets.json");
        // Listing tests is a successful, side-effect-free consumer on every platform.
        fs::write(
            &presets,
            json!({"probe":{
                "command":std::env::current_exe().unwrap(), "args":["--list"]
            }})
            .to_string(),
        )
        .unwrap();
        let ws = Workspace::open(
            &repo,
            dir.path(),
            Configuration {
                bundle: Some(bundle),
                consumer_presets: Some(presets),
                ..Default::default()
            },
        )
        .unwrap();
        let setup = ws
            .prepare("warlock_arcana_init", &json!({"languages":["python"]}))
            .unwrap()
            .execute(true)
            .unwrap();
        assert!(setup["analysis"]["generation"].is_string());
        fs::write(source, "def replacement():\n    return 42\n").unwrap();
        Self {
            dir,
            ws,
            before: setup["analysis"]["generation"].clone(),
        }
    }

    fn call(&self, name: &str, args: Value) -> Value {
        self.ws.prepare(name, &args).unwrap().execute(true).unwrap()
    }

    fn state(&self) -> Value {
        self.call("warlock_status", json!({}))["analysis"].clone()
    }

    fn assert_pair(&self, result: &Value) {
        let head = &result["analysis"]["generation"];
        assert!(head.is_string(), "{result}");
        assert_ne!(head, &self.before);
        let state = self.state();
        assert_eq!(&state["generation"], head);
        assert_eq!(state["snapshot_id"], result["analysis"]["snapshot_id"]);
        let old = self.call("warlock_arcana_stats", json!({"snapshot":self.before}));
        assert_eq!(old["snapshot"], self.before);
        let current = self.call(
            "warlock_arcana_resolve_symbol",
            json!({"name":"replacement"}),
        );
        assert_eq!(&current["snapshot"], head);
        assert_eq!(current["result"]["nodes"][0]["path"], "worker.py");
        let facts = self.call(
            "warlock_arcana_find",
            json!({"query":"replacement","snapshot":head}),
        );
        assert_eq!(facts["snapshot_id"], state["snapshot_id"]);
        assert_eq!(facts["result"][0]["path"], "worker.py");
    }
}

fn object_count(root: &Path) -> usize {
    fs::read_dir(root.join("objects"))
        .unwrap()
        .map(|dir| fs::read_dir(dir.unwrap().path()).unwrap().count())
        .sum()
}

impl Checkout {
    fn waiting_consumer(&self) -> std::path::PathBuf {
        fs::write(
            self.dir.path().join("presets.json"),
            json!({"probe":{
                "command":std::env::current_exe().unwrap(),
                "args":["--exact","waiting_consumer","--ignored","--nocapture"],
                "timeout_seconds":30
            }})
            .to_string(),
        )
        .unwrap();
        self.call("warlock_arcana_consumer_add", json!({"name":"probe"}));
        self.dir.path().join("repo/.warlock/arcana/v2")
    }
}

// The test executable is a portable consumer. Its open lock proves it has
// started and lets the test observe its termination without PID reuse races.
#[test]
#[ignore = "invoked as an approved consumer in a disposable checkout"]
fn waiting_consumer() {
    let state = std::path::PathBuf::from(std::env::var_os("ARCANA_STATE_ROOT").unwrap());
    let lock = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(state.join("test-consumer.lock"))
        .unwrap();
    lock.lock().unwrap();
    fs::write(state.join("test-consumer.started"), "ready").unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

fn assert_waiting_consumer_stopped(state: &Path, analysis: &Value) {
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(state.join("test-consumer.lock"))
        .unwrap();
    assert!(lock.try_lock().is_ok(), "consumer still holds its lock");
    assert!(!state.join("consumer-state/probe.json").exists());
    let pending = fs::read_dir(state.join("consumer-pending"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(pending.len(), 1);
    let receipt: Value = serde_json::from_slice(&fs::read(pending[0].path()).unwrap()).unwrap();
    assert_eq!(receipt["generation"], analysis["generation"]);
    assert_eq!(receipt["snapshot_id"], analysis["snapshot_id"]);
}

#[test]
fn watch_stop_cancels_live_consumer_and_keeps_published_pair_and_pending_receipt() {
    let checkout = Checkout::changed();
    let repo = checkout.dir.path().join("repo");
    // Start from the initialized content so startup itself has no delivery.
    fs::write(repo.join("worker.py"), "def old_name():\n    return 1\n").unwrap();
    let state = checkout.waiting_consumer();
    let watch = checkout.call("warlock_arcana_watch_start", json!({}));
    assert_eq!(watch["running"], true);
    fs::write(
        repo.join("worker.py"),
        "def replacement():\n    return 42\n",
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !state.join("test-consumer.started").is_file() {
        assert!(Instant::now() < deadline, "watch consumer did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(state.join("test-consumer.lock"))
        .unwrap();
    assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
    drop(lock);
    let ws = Arc::clone(&checkout.ws);
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = ws
            .prepare("warlock_arcana_watch_stop", &json!({}))
            .and_then(|call| call.execute(true));
        let _ = send.send(result);
    });
    let stopped = receive
        .recv_timeout(Duration::from_secs(10))
        .expect("watch stop timed out")
        .unwrap();
    assert_eq!(stopped["running"], false);
    let analysis = checkout.state();
    checkout.assert_pair(&json!({"analysis":analysis}));
    assert_waiting_consumer_stopped(&state, &analysis);
}

#[test]
fn explicit_consumer_run_cancellation_stops_child_and_keeps_pending_receipt() {
    let checkout = Checkout::changed();
    let scan = checkout.call("warlock_arcana_scan", json!({}));
    checkout.assert_pair(&scan);
    let state = checkout.waiting_consumer();
    let call = checkout
        .ws
        .prepare("warlock_arcana_consumer_run", &json!({"name":"probe"}))
        .unwrap();
    let started = || state.join("test-consumer.started").is_file();
    let start = Instant::now();
    let error = call.execute_with_cancel(true, started).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(15), "{error}");
    assert!(started());
    assert!(error.message.contains("cancelled"), "{error:?}");
    assert_waiting_consumer_stopped(&state, &scan["analysis"]);
    checkout.assert_pair(&scan);
}

#[test]
fn cancel_after_analysis_preserves_one_complete_head_and_allows_retry() {
    let checkout = Checkout::changed();
    let state = checkout.state();
    let store = checkout.dir.path().join("repo/.warlock/arcana/v2");
    let original = object_count(&store);
    // Wait until real new fact objects exist. No timer or assumption about poll counts.
    let scan = checkout
        .ws
        .prepare("warlock_arcana_scan", &json!({}))
        .unwrap();
    let error = scan
        .execute_with_cancel(true, || object_count(&store) > original)
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert_eq!(checkout.state(), state);
    assert!(!store.join("PENDING").exists());
    let retry = checkout.call("warlock_arcana_scan", json!({}));
    assert_ne!(retry["analysis"]["generation"], checkout.before);
    assert_eq!(retry["analysis"]["outcome"], "published");
}

#[test]
fn cancellation_after_head_replacement_reports_a_complete_pair() {
    let checkout = Checkout::changed();
    let store = checkout.dir.path().join("repo/.warlock/arcana/v2");
    let head = store.join("CURRENT");
    let old = fs::read(&head).unwrap();
    let scan = checkout
        .ws
        .prepare("warlock_arcana_scan", &json!({}))
        .unwrap();
    let result = scan
        .execute_with_cancel(true, || fs::read(&head).unwrap() != old)
        .unwrap();
    assert!(!store.join("PENDING").exists());
    checkout.assert_pair(&result);
}

#[test]
fn cancellation_after_consumers_retains_their_receipt_and_published_pair() {
    let checkout = Checkout::changed();
    checkout.call("warlock_arcana_consumer_add", json!({"name":"probe"}));
    let receipt = checkout
        .dir
        .path()
        .join("repo/.warlock/arcana/v2/consumer-state/probe.json");
    assert!(!receipt.exists());
    let scan = checkout
        .ws
        .prepare("warlock_arcana_scan", &json!({}))
        .unwrap();
    let result = scan
        .execute_with_cancel(true, || receipt.is_file())
        .unwrap();
    assert!(receipt.is_file());
    checkout.assert_pair(&result);
}

#[test]
fn cancelled_language_refresh_reports_saved_configuration_and_retry() {
    let checkout = Checkout::changed();
    let state = checkout.state();
    let root = checkout.dir.path().join("repo/.warlock/arcana/v2");
    let select = checkout
        .ws
        .prepare(
            "warlock_arcana_set_languages",
            &json!({"languages":["ruby"]}),
        )
        .unwrap();
    let saved = || arcana::config::load_at(&root).unwrap().enabled_languages == ["ruby"];
    let error = select.execute_with_cancel(true, saved).unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(saved());
    assert!(
        error.message.contains("saved") && error.message.contains("warlock_arcana_scan"),
        "{error}"
    );
    assert_eq!(checkout.state()["generation"], state["generation"]);
    let retry = checkout.call("warlock_arcana_scan", json!({}));
    assert_ne!(retry["analysis"]["generation"], checkout.before);
    assert_eq!(retry["analysis"]["outcome"], "published");
    assert!(
        arcana::Store::new(root)
            .current()
            .unwrap()
            .1
            .language("python")
            .is_none()
    );
}

#[test]
fn no_change_skips_approved_delivery_and_preserves_the_lease() {
    let checkout = Checkout::changed();
    checkout.call("warlock_arcana_consumer_add", json!({"name":"probe"}));
    let result = checkout.call("warlock_arcana_scan", json!({}));
    checkout.assert_pair(&result);
    let state = checkout.dir.path().join("repo/.warlock/arcana/v2");
    let receipt = state.join("consumer-state/probe.json");
    assert!(receipt.is_file());
    fs::remove_file(&receipt).unwrap();
    let again = checkout.call("warlock_arcana_scan", json!({}));
    assert_eq!(again["analysis"]["outcome"], "unchanged");
    assert_eq!(
        again["analysis"]["generation"],
        result["analysis"]["generation"]
    );
    assert!(!receipt.exists());
    let repo = checkout.dir.path().join("repo");
    let reader =
        arcana::publication::pin_repository(&repo, &state, checkout.before.as_str()).unwrap();
    let preview = checkout.call("warlock_arcana_gc_preview", json!({"retain":0}));
    let gc = checkout
        .ws
        .prepare(
            "warlock_arcana_gc_apply",
            &json!({"retain":0,"preview":preview["preview"]}),
        )
        .unwrap();
    assert!(gc.execute(true).is_err());
    assert!(reader.protocol().is_ok());
}

#[test]
fn a_changed_preset_cannot_run_on_a_prior_approval() {
    let checkout = Checkout::changed();
    checkout.call("warlock_arcana_consumer_add", json!({"name":"probe"}));
    let prepared = checkout
        .ws
        .prepare("warlock_arcana_scan", &json!({}))
        .unwrap();
    fs::write(checkout.dir.path().join("presets.json"), "{}").unwrap();
    assert_eq!(
        prepared.execute(true).unwrap_err().code,
        "unapproved_consumer"
    );
    assert_eq!(checkout.state()["generation"], checkout.before);
}

#[test]
fn a_competing_writer_cannot_replace_either_half_of_the_head() {
    let checkout = Checkout::changed();
    let state = checkout.dir.path().join("repo/.warlock/arcana/v2");
    let writer = arcana::Store::new(&state).lock().unwrap();
    let result = checkout
        .ws
        .prepare("warlock_arcana_scan", &json!({}))
        .unwrap()
        .execute(true);
    assert!(result.is_err());
    assert_eq!(checkout.state()["generation"], checkout.before);
    drop(writer);
    checkout.assert_pair(&checkout.call("warlock_arcana_scan", json!({})));
}
