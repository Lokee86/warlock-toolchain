#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use arcana::managed::Arcana;
use arcana_index::IndexBuilder;
use arcana_index::{
    AdapterError, AdapterHost, AdapterRequest, Analysis, FactHeader, LanguageAdapter, content_id,
};

use support::TestDirectory;

struct FixtureAdapter {
    scoped_requests: Mutex<Vec<bool>>,
    frontend: Option<PathBuf>,
    replacement: Mutex<Option<(&'static str, bool)>>,
}

impl FixtureAdapter {
    fn new() -> Self {
        Self {
            scoped_requests: Mutex::new(Vec::new()),
            frontend: None,
            replacement: Mutex::new(None),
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

    fn frontend_fingerprint(&self) -> Result<Option<String>, AdapterError> {
        self.frontend
            .as_ref()
            .map(|path| fs::read(path).map(|bytes| content_id(&bytes)))
            .transpose()
            .map_err(Into::into)
    }

    fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
        let scoped = !request.changed_files.is_empty();
        self.scoped_requests.lock().unwrap().push(scoped);
        let mut header = if scoped {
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
        if let Some(frontend) = &self.frontend {
            // Read the version in use for this invocation before mimicking an
            // installation replacing the frontend while the invocation runs.
            header.adapter_version = fs::read_to_string(frontend)?;
            if let Some((replacement, fallback)) = self.replacement.lock().unwrap().take() {
                fs::write(frontend, replacement)?;
                if fallback {
                    assert!(scoped);
                    return Err(
                        std::io::Error::other("retry fixture against the full repository").into(),
                    );
                }
            }
        }
        Ok(Analysis::new(header, Vec::new()))
    }
}

#[test]
fn adapter_fingerprint_drift_forces_full_scan_without_source_changes() {
    let root = TestDirectory::new("phase5-adapter-drift");
    let repository = root.path.join("repository");
    let adapter_root = root.path.join("adapters");

    write(&repository, "a.py", "value = 1\n");
    let adapter = Arc::new(FixtureAdapter::new());
    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter.clone());
    let (engine, initial) = Arcana::initialize_with_host(&repository, host).unwrap();
    let (_, mut previous) = engine.store().current().unwrap();
    let mut stale = previous.language("python").unwrap().clone();
    // A previously installed adapter can change independently of source.
    // A legacy entry has no index to invalidate with its stale fingerprint.
    stale.adapter_fingerprint = "sha256:outdated-adapter".into();
    stale.dependency_index_id.clear();
    previous = previous.with_language(stale);
    let outdated = engine.store().prepare(&previous).unwrap();
    assert_ne!(outdated, initial.snapshot_id);

    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter.clone());
    let stale_store = engine.store().selected(&outdated).unwrap();
    let result = IndexBuilder {
        repository: &repository,
        host: &host,
        store: &stale_store,
        enabled_languages: &["python".into()],
    }
    .prepare(None, None, &|| false)
    .unwrap()
    .unwrap();
    assert!(result.changed.is_empty());
    assert_eq!(result.languages, vec!["python"]);
    assert_ne!(result.snapshot_id, outdated);
    assert_eq!(*adapter.scoped_requests.lock().unwrap(), vec![false, false]);
    let updated = engine.store().load_snapshot(&result.snapshot_id).unwrap();
    let python = updated.language("python").unwrap();
    assert_ne!(python.adapter_fingerprint, "sha256:outdated-adapter");
    assert!(!python.dependency_index_id.is_empty());
}

#[test]
fn frontend_replaced_during_analysis_cannot_publish_old_facts_with_new_fingerprint() {
    let root = TestDirectory::new("frontend-replaced-during-analysis");
    let repository = root.path.join("repository");
    let adapter_root = root.path.join("adapters");
    write(&repository, "a.py", "value = 1\n");
    write(&adapter_root, "frontend", "first");
    let adapter = Arc::new(FixtureAdapter {
        frontend: Some(adapter_root.join("frontend")),
        ..FixtureAdapter::new()
    });
    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter.clone());
    let (engine, initial) = Arcana::initialize_with_host(&repository, host).unwrap();

    for (expected, force, fallback) in [
        ("second", false, false),
        ("third", true, false),
        ("fourth", false, true),
    ] {
        let (previous, _) = engine.store().current().unwrap();
        write(&repository, "a.py", &format!("value = {expected:?}\n"));
        *adapter.replacement.lock().unwrap() = Some((expected, fallback));
        let result = if force {
            engine.rebuild(&[])
        } else {
            engine.scan()
        };
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("python adapter changed during analysis"),
            "{error}"
        );
        assert_eq!(engine.store().current().unwrap().0, previous);
        assert!(!engine.state_root().join("PENDING").exists());

        let retried = engine.scan().unwrap();
        assert_ne!(retried.snapshot_id, previous);
        let (_, manifest) = engine.store().current().unwrap();
        assert_eq!(
            manifest.language("python").unwrap().adapter_version,
            expected
        );
        let unchanged = engine.scan().unwrap();
        assert_eq!(unchanged.mode, "existing");
        assert_eq!(unchanged.generation, retried.generation);
    }
    assert_ne!(engine.store().current().unwrap().0, initial.snapshot_id);
    assert_eq!(
        *adapter.scoped_requests.lock().unwrap(),
        [false, true, false, false, false, true, false, false]
    );
}

fn write(root: &std::path::Path, relative: &str, data: &str) {
    let path = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}
