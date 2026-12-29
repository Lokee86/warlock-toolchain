#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;
use std::sync::{Arc, Mutex};

use arcana::managed::Arcana;
use arcana_index::IndexBuilder;
use arcana_index::{
    AdapterError, AdapterHost, AdapterRequest, Analysis, FactHeader, LanguageAdapter,
};

use support::TestDirectory;

struct FixtureAdapter {
    scoped_requests: Mutex<Vec<bool>>,
}

impl FixtureAdapter {
    fn new() -> Self {
        Self {
            scoped_requests: Mutex::new(Vec::new()),
        }
    }
}

impl LanguageAdapter for FixtureAdapter {
    fn implementation_version(&self) -> &'static str {
        "test"
    }
    fn implementation_fingerprint(&self) -> String {
        "fixture".into()
    }

    fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
        let scoped = !request.changed_files.is_empty();
        self.scoped_requests.lock().unwrap().push(scoped);
        let header = if scoped {
            FactHeader {
                adapter_version: "test".into(),
                changed_files: Some(request.changed_files.clone()),
                language: request.language.clone(),
                mode: Some("incremental".into()),
                record: "lexicon".into(),
                removed_files: Some(Vec::new()),
                repository: "repo".into(),
                schema_version: 1,
                shared_complete: Some(true),
            }
        } else {
            FactHeader {
                adapter_version: "test".into(),
                changed_files: None,
                language: request.language.clone(),
                mode: None,
                record: "lexicon".into(),
                removed_files: None,
                repository: "repo".into(),
                schema_version: 1,
                shared_complete: None,
            }
        };
        Ok(Analysis::new(header, Vec::new()))
    }
}

#[test]
fn repository_scan_runs_full_noop_then_incremental_transaction() {
    let root = TestDirectory::new("scan-engine");
    let repository = root.path.join("repository");
    let adapter_root = root.path.join("adapters");

    write(&repository, "a.py", "value = 1\n");
    write(&repository, "pyproject.toml", "[project]\nname='sample'\n");
    write(&adapter_root, "python/adapter.py", "version = 1\n");

    let adapter = Arc::new(FixtureAdapter::new());
    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter.clone());
    let (engine, first) = Arcana::initialize_with_host(&repository, host).unwrap();
    assert_eq!(first.languages, vec!["python"]);
    assert!(first.changed.is_empty());
    let first_head = &first.generation;

    let second = engine.scan().unwrap();
    assert_eq!(second.snapshot_id, first.snapshot_id);
    assert!(second.changed.is_empty());
    assert!(second.languages.is_empty());
    assert_eq!(&second.generation, first_head);

    write(&repository, "a.py", "value = 2\n");
    let third = engine.scan().unwrap();
    assert_ne!(third.snapshot_id, first.snapshot_id);
    assert_eq!(third.languages, vec!["python"]);
    assert_eq!(third.changed.len(), 1);
    assert_eq!(third.changed[0].status, "M");
    assert_eq!(third.changed[0].new, "a.py");
    assert_ne!(&third.generation, first_head);
    assert_eq!(*adapter.scoped_requests.lock().unwrap(), vec![false, true]);

    let (_, current) = engine.store().current().unwrap();
    assert_eq!(
        current.state_commit,
        arcana_index::repository::source_digest(&engine.state_root().join("source-state-v1"))
            .unwrap()
    );
    assert!(current.language("python").is_some());
}

#[test]
fn interstack_drift_forces_refresh_without_ordinary_adapter_work() {
    let root = TestDirectory::new("scan-engine-interstack-drift");
    let repository = root.path.join("repository");
    let adapter_root = root.path.join("adapters");

    write(&repository, "a.py", "value = 1\n");
    write(&adapter_root, "python/adapter.py", "version = 1\n");

    let adapter = Arc::new(FixtureAdapter::new());
    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter.clone());
    let (engine, first) = Arcana::initialize_with_host(&repository, host).unwrap();
    let (_, mut stale_manifest) = engine.store().current().unwrap();
    let mut stale_interstack = stale_manifest
        .language(arcana_index::interstack::LANGUAGE)
        .expect("interstack entry")
        .clone();
    stale_interstack.adapter_fingerprint = format!("sha256:{}", "0".repeat(64));
    stale_manifest = stale_manifest.with_language(stale_interstack);
    let stale_snapshot = engine.store().prepare(&stale_manifest).unwrap();
    assert_ne!(stale_snapshot, first.snapshot_id);

    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter.clone());
    let stale_store = engine.store().selected(&stale_snapshot).unwrap();
    let refreshed = IndexBuilder {
        repository: &repository,
        host: &host,
        store: &stale_store,
        enabled_languages: &["python".into()],
    }
    .prepare(None, None, &|| false)
    .unwrap()
    .unwrap();
    assert!(refreshed.changed.is_empty());
    assert!(refreshed.languages.is_empty());
    assert_ne!(refreshed.snapshot_id, stale_snapshot);
    assert_eq!(*adapter.scoped_requests.lock().unwrap(), vec![false]);

    let current = engine
        .store()
        .load_snapshot(&refreshed.snapshot_id)
        .unwrap();
    assert_eq!(
        current
            .language(arcana_index::interstack::LANGUAGE)
            .unwrap()
            .adapter_fingerprint,
        arcana_index::interstack::adapter_fingerprint()
    );
}

fn write(root: &std::path::Path, relative: &str, data: &str) {
    let path = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}
