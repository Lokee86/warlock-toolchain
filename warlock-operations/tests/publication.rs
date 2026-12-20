use std::fs;
use std::path::Path;
use std::sync::Arc;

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
            .prepare("warlock_lexicon_init", &json!({"languages":["python"]}))
            .unwrap()
            .execute(true)
            .unwrap();
        assert_eq!(setup["state"]["graph_matches_lexicon"], true);
        fs::write(source, "def replacement():\n    return 42\n").unwrap();
        Self {
            dir,
            ws,
            before: setup["state"]["lexicon"].clone(),
        }
    }

    fn call(&self, name: &str, args: Value) -> Value {
        self.ws.prepare(name, &args).unwrap().execute(true).unwrap()
    }

    fn state(&self) -> Value {
        self.call("warlock_status", json!({}))["state"].clone()
    }

    fn recover(&self, state: &Value) {
        assert_ne!(state["lexicon"], self.before);
        assert_eq!(state["arcana"], self.before);
        assert_eq!(state["graph_matches_lexicon"], false);
        assert_eq!(self.state(), *state);
        let query = self.ws.prepare("warlock_arcana_stats", &json!({})).unwrap();
        assert_eq!(query.execute(false).unwrap_err().code, "needs_sync");
        let old = self.call("warlock_arcana_stats", json!({"snapshot":self.before}));
        assert_eq!(old["snapshot"], self.before);

        // A sync retry must use the published facts, even if the checkout has changed again.
        fs::write(
            self.dir.path().join("repo/worker.py"),
            "def not_scanned(): pass\n",
        )
        .unwrap();
        let synced = self.call("warlock_arcana_sync", json!({}));
        assert_eq!(synced["snapshot"], state["lexicon"]);
        assert_eq!(synced["state"]["graph_matches_lexicon"], true);
        let result = self.call(
            "warlock_arcana_resolve_symbol",
            json!({"name":"replacement"}),
        );
        assert_eq!(result["result"]["nodes"][0]["path"], "worker.py");
    }
}

fn object_count(root: &Path) -> usize {
    fs::read_dir(root.join("objects"))
        .unwrap()
        .map(|dir| fs::read_dir(dir.unwrap().path()).unwrap().count())
        .sum()
}

#[test]
fn cancel_after_analysis_preserves_both_heads_and_allows_retry() {
    let checkout = Checkout::changed();
    let state = checkout.state();
    let store = checkout.dir.path().join("repo/.warlock/lexicon");
    let original = object_count(&store);
    // Wait until real new fact objects exist. No timer or assumption about poll counts.
    let scan = checkout
        .ws
        .prepare("warlock_lexicon_scan", &json!({}))
        .unwrap();
    let error = scan
        .execute_with_cancel(true, || object_count(&store) > original)
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert_eq!(checkout.state(), state);
    assert!(!store.join("PENDING").exists());
    let retry = checkout.call("warlock_lexicon_scan", json!({}));
    assert_ne!(retry["state"]["lexicon"], checkout.before);
    assert_eq!(retry["state"]["graph_matches_lexicon"], true);
}

#[test]
fn cancellation_at_publication_keeps_committed_facts_and_skips_graph_sync() {
    let checkout = Checkout::changed();
    let store = checkout.dir.path().join("repo/.warlock/lexicon");
    let head = store.join("CURRENT");
    let old = fs::read(&head).unwrap();
    let scan = checkout
        .ws
        .prepare("warlock_lexicon_scan", &json!({}))
        .unwrap();
    let error = scan
        .execute_with_cancel(true, || fs::read(&head).unwrap() != old)
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(!store.join("PENDING").exists());
    checkout.recover(&checkout.state());
}

#[test]
fn cancellation_after_consumers_skips_sync() {
    let checkout = Checkout::changed();
    checkout.call("warlock_lexicon_consumer_add", json!({"name":"probe"}));
    let receipt = checkout
        .dir
        .path()
        .join("repo/.warlock/lexicon/consumer-state/probe.json");
    assert!(!receipt.exists());
    let scan = checkout
        .ws
        .prepare("warlock_lexicon_scan", &json!({}))
        .unwrap();
    let error = scan
        .execute_with_cancel(true, || receipt.is_file())
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(receipt.is_file());
    checkout.recover(&checkout.state());
}

#[test]
fn cancelled_language_refresh_reports_saved_configuration_and_retry() {
    let checkout = Checkout::changed();
    let state = checkout.state();
    let root = checkout.dir.path().join("repo/.warlock/lexicon");
    let select = checkout
        .ws
        .prepare(
            "warlock_lexicon_set_languages",
            &json!({"languages":["ruby"]}),
        )
        .unwrap();
    let saved = || lexicon::config::load_at(&root).unwrap().enabled_languages == ["ruby"];
    let error = select.execute_with_cancel(true, saved).unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(saved());
    assert!(
        error.message.contains("saved") && error.message.contains("warlock_lexicon_scan"),
        "{error}"
    );
    assert_eq!(checkout.state(), state);
    let retry = checkout.call("warlock_lexicon_scan", json!({}));
    assert_ne!(retry["state"]["lexicon"], checkout.before);
    assert_eq!(retry["state"]["graph_matches_lexicon"], true);
    assert!(
        lexicon::Store::new(root)
            .current()
            .unwrap()
            .1
            .language("python")
            .is_none()
    );
}

#[test]
fn cancellation_reports_publication_recovered_before_discovery() {
    let checkout = Checkout::changed();
    let repo = checkout.dir.path().join("repo");
    let root = repo.join(".warlock/lexicon");
    let store = lexicon::Store::new(&root);
    let (old, base) = store.current().unwrap();
    // Recreate an interruption after the source state advanced but before CURRENT did.
    lexicon::Lexicon::open_at(&repo, &root, None)
        .unwrap()
        .scan()
        .unwrap();
    let (new, manifest) = store.current().unwrap();
    assert_ne!(new, old);
    fs::write(root.join("CURRENT"), format!("{old}\n")).unwrap();
    store
        .write_pending(&base.state_commit, true, &manifest)
        .unwrap();

    let scan = checkout
        .ws
        .prepare("warlock_lexicon_scan", &json!({}))
        .unwrap();
    let error = scan
        .execute_with_cancel(true, || !root.join("PENDING").exists())
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(error.message.contains(&new), "{error}");
    assert_eq!(checkout.state()["lexicon"], new);
    checkout.recover(&checkout.state());
}

#[test]
fn sync_failure_reports_both_heads_and_recovers_without_rescanning() {
    let checkout = Checkout::changed();
    let lock = checkout.dir.path().join("repo/.warlock/arcana/LOCK");
    let guard = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock)
        .unwrap();
    guard.lock().unwrap();
    let scan = checkout.call("warlock_lexicon_scan", json!({}));
    assert_eq!(scan["sync_error"]["code"], "command_failed", "{scan}");
    drop(guard);
    checkout.recover(&scan["state"]);
}
