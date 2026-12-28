#[path = "../index/tests/support/mod.rs"]
mod support;

use std::sync::Arc;

use arcana::managed::{Arcana, load_config};
use arcana_index::{AdapterHost, GcOptions};

use support::TestDirectory;
use support::scan_adapter::{FixtureAdapter, write};

#[test]
fn initialize_open_and_scan_use_public_library_handle() {
    let fixture = Fixture::new("public-api");
    let adapter = Arc::new(FixtureAdapter::new(false));
    let host = fixture.host(adapter.clone());

    let (lexicon, report) = Arcana::initialize_with_host(&fixture.repository, host).unwrap();

    assert_eq!(report.languages, vec!["python"]);
    assert!(report.changed.is_empty());
    assert_eq!(*adapter.requests.lock().unwrap(), vec![false]);
    assert_eq!(lexicon.repository(), fixture.repository.as_path());
    assert_eq!(
        lexicon.state_root(),
        fixture.repository.join(".warlock/arcana/v2").as_path()
    );
    assert_eq!(lexicon.adapter_root(), fixture.adapter_root.as_path());

    let current = lexicon.scan().unwrap();
    assert_eq!(current.snapshot_id, report.snapshot_id);
    assert!(current.languages.is_empty());
    assert_eq!(*adapter.requests.lock().unwrap(), vec![false]);

    let opened = Arcana::open(&fixture.repository).unwrap();
    assert_eq!(opened.repository(), fixture.repository.as_path());
    assert_eq!(opened.adapter_root(), fixture.adapter_root.as_path());
    assert_eq!(opened.store().current().unwrap().0, report.snapshot_id);

    let export = fixture.repository.join("export");
    opened.export("CURRENT", &export, &[]).unwrap();
    assert!(export.join("python.jsonl").exists());

    let gc = opened
        .garbage_collect(GcOptions { keep_snapshots: 1 }, true)
        .unwrap();
    assert!(gc.dry_run);
}

#[test]
fn explicit_store_stays_selected_when_preferred_directory_appears() {
    let fixture = Fixture::new("public-api-bound-store");
    let repo = &fixture.repository;
    std::fs::create_dir(repo.join(".lexicon")).unwrap();
    let selected = fixture.adapter_root.parent().unwrap().join("external/v2");
    let preferred = repo.join(".warlock/arcana/v2");
    std::fs::create_dir_all(&preferred).unwrap();
    assert_eq!(arcana::managed::state_root(repo), preferred);

    let host = || fixture.host(Arc::new(FixtureAdapter::new(false)));
    let (handle, report) = Arcana::initialize_at(repo, &selected, host(), None).unwrap();
    assert_eq!(
        handle.status().unwrap().current_snapshot_id,
        Some(report.snapshot_id)
    );
    let languages = vec!["python".to_owned()];
    arcana::managed::config::update_enabled_languages_at(repo, &selected, &languages).unwrap();
    let opened = Arcana::open_at(repo, &selected, Some(host())).unwrap();
    assert_eq!(opened.status().unwrap().enabled_languages, languages);
    write(repo, "a.py", "value = 2\n");
    let next = opened.scan().unwrap();
    assert_eq!(opened.store().current().unwrap().0, next.snapshot_id);
    assert!(preferred.read_dir().unwrap().next().is_none());
}

#[test]
fn pinned_layout_rejects_unexcluded_source_directories() {
    let fixture = Fixture::new("public-api-unexcluded-store");
    let repo = &fixture.repository;
    let cache = repo.join("cache");
    write(&cache, "helper.py", "value = 1\n");
    let host = fixture.host(Arc::new(FixtureAdapter::new(false)));
    assert!(Arcana::initialize_at(repo, &cache, host, None).is_err());
    assert!(!cache.join("config.json").exists());
    assert!(!cache.join("CURRENT").exists());
    arcana::managed::save_config(repo, &fixture.adapter_root).unwrap();
    std::fs::copy(
        arcana::managed::config_path(repo),
        cache.join("config.json"),
    )
    .unwrap();
    assert!(Arcana::open_at(repo, &cache, None).is_err());
}

#[test]
fn reinitialize_is_refused_and_rebuild_preserves_configured_languages() {
    let fixture = Fixture::new("public-api-reinitialize");
    write(&fixture.repository, "main.go", "package main\n");
    write(&fixture.adapter_root, "go/adapter.go", "version = 1\n");

    let adapter = Arc::new(FixtureAdapter::new(false));
    let host = fixture.host(adapter.clone());
    let enabled = vec!["python".to_owned()];
    let (_, first) =
        Arcana::initialize_with_host_and_languages(&fixture.repository, host, &enabled).unwrap();
    assert_eq!(first.languages, vec!["python"]);
    assert_eq!(*adapter.requests.lock().unwrap(), vec![false]);

    let host = fixture.host(adapter.clone());
    assert!(Arcana::initialize_with_host(&fixture.repository, host).is_err());
    let opened =
        Arcana::open_with_host(&fixture.repository, fixture.host(adapter.clone())).unwrap();
    assert_eq!(opened.store().current().unwrap().0, first.snapshot_id);
    let second = opened.rebuild(&[]).unwrap();
    assert_eq!(second.languages, vec!["python"]);
    assert_eq!(*adapter.requests.lock().unwrap(), vec![false, false]);

    let config = load_config(&fixture.repository).unwrap();
    assert_eq!(config.enabled_languages, vec!["python"]);
}

#[test]
fn open_requires_initialized_configuration() {
    let root = TestDirectory::new("public-api-missing-config");
    let repository = root.path.join("repository");
    std::fs::create_dir_all(&repository).unwrap();

    let error = Arcana::open(&repository).err().expect("open should fail");
    assert!(error.to_string().contains("read Arcana configuration"));
}

struct Fixture {
    _root: TestDirectory,
    repository: std::path::PathBuf,
    adapter_root: std::path::PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = TestDirectory::new(name);
        let repository = root.path.join("repository");
        let adapter_root = root.path.join("adapters");
        write(&repository, "a.py", "value = 1\n");
        write(&adapter_root, "python/adapter.py", "version = 1\n");
        Self {
            _root: root,
            repository,
            adapter_root,
        }
    }

    fn host(&self, adapter: Arc<FixtureAdapter>) -> AdapterHost {
        let mut host = AdapterHost::new(&self.adapter_root);
        host.register("python", adapter);
        host
    }
}
