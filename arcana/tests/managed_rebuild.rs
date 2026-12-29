#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs::{FileTimes, OpenOptions};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use arcana::managed::Arcana;
use arcana_index::{AdapterHost, content_id};

use support::TestDirectory;
use support::scan_adapter::{FixtureAdapter, write};

fn set_mtime(path: &Path, modified: SystemTime) {
    OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
}

#[test]
fn rebuild_without_languages_rebuilds_all_selected_source_languages() {
    let root = TestDirectory::new("rebuild-all");
    let repository = root.path.join("repository");
    let adapters = root.path.join("adapters");
    write(&repository, "main.py", "value = 1\n");
    write(&repository, "main.rb", "value = 1\n");
    write(&adapters, "python/adapter.py", "version = 1\n");
    write(&adapters, "ruby/adapter.rb", "version = 1\n");

    let python = Arc::new(FixtureAdapter::new(false));
    let ruby = Arc::new(FixtureAdapter::new(false));
    let mut host = AdapterHost::new(&adapters);
    host.register("python", python.clone());
    host.register("ruby", ruby.clone());

    let (lexicon, _) = Arcana::initialize_with_host(&repository, host).unwrap();
    python.requests.lock().unwrap().clear();
    ruby.requests.lock().unwrap().clear();

    let report = lexicon.rebuild(&[]).unwrap();
    assert_eq!(report.languages, vec!["python", "ruby"]);
    assert_eq!(*python.requests.lock().unwrap(), vec![false]);
    assert_eq!(*ruby.requests.lock().unwrap(), vec![false]);
    assert!(!report.snapshot_id.is_empty());
}

#[test]
fn rebuild_hashes_changed_contents_even_when_size_and_mtime_match() {
    let root = TestDirectory::new("rebuild-same-mtime");
    let repo = root.path.join("repo");
    let source = repo.join("main.py");
    let modified = SystemTime::now() - Duration::from_secs(30);
    write(&repo, "main.py", "def old():\n    return 1\n");
    set_mtime(&source, modified);
    let (arcana, initial) =
        Arcana::initialize_with_host(&repo, AdapterHost::new(root.path.join("adapters"))).unwrap();

    let updated = "def new():\n    return 1\n";
    write(&repo, "main.py", updated);
    set_mtime(&source, modified);
    let rebuilt = arcana.rebuild(&[]).unwrap();
    assert_ne!(rebuilt.snapshot_id, initial.snapshot_id);
    let (_, manifest) = arcana.store().current().unwrap();
    let files = manifest.language("python").unwrap().files.as_ref().unwrap();
    assert_eq!(files[0].content_id, content_id(updated.as_bytes()));
}

#[test]
fn selective_rebuild_preserves_project_config_and_renames() {
    let root = TestDirectory::new("rebuild-config");
    let repo = root.path.join("repo");
    write(&repo, "main.py", "value = 1\n");
    write(&repo, "main.rb", "value = 2\n");
    write(&repo, "pyproject.toml", "[project]\nname = 'old'\n");
    let mut host = AdapterHost::new(root.path.join("adapters"));
    host.register(
        "python",
        Arc::new(arcana_index::adapters::python::PythonAdapter),
    );
    host.register("ruby", Arc::new(FixtureAdapter::new(false)));
    let (lex, _) = Arcana::initialize_with_host(&repo, host).unwrap();
    let ruby = ["ruby".into()];

    write(&repo, "pyproject.toml", "[project]\nname = 'updated'\n");
    lex.rebuild(&ruby).unwrap();
    lex.rebuild(&ruby).unwrap();
    let config = lex.scan().unwrap();
    assert_eq!(config.languages, ["python"]);
    assert_eq!(config.changed[0].new, "pyproject.toml");

    std::fs::rename(repo.join("main.py"), repo.join("moved.py")).unwrap();
    lex.rebuild(&ruby).unwrap();
    let moved = lex.scan().unwrap();
    assert_eq!(moved.languages, ["python"]);
    assert_eq!(moved.changed.len(), 1);
    assert_eq!(moved.changed[0].old, "main.py");
    assert_eq!(moved.changed[0].new, "moved.py");
    assert!(lex.scan().unwrap().changed.is_empty());
}

#[test]
fn selective_rebuild_requires_a_baseline_to_preserve_skipped_changes() {
    let root = TestDirectory::new("rebuild-state");
    let repo = root.path.join("repo");
    write(&repo, "main.py", "value = 1\n");
    write(&repo, "main.rb", "value = 2\n");
    let mut host = AdapterHost::new(root.path.join("adapters"));
    host.register("python", Arc::new(FixtureAdapter::new(false)));
    host.register("ruby", Arc::new(FixtureAdapter::new(false)));
    let (lex, init) = Arcana::initialize_with_host(&repo, host).unwrap();
    let state = lex.state_root().join("source-state-v1");
    std::fs::remove_file(&state).unwrap();
    write(&repo, "main.py", "value = 111\n");
    let err = lex.rebuild(&["ruby".into()]).unwrap_err();
    assert!(err.to_string().contains("arcana scan"));
    assert_eq!(lex.store().current().unwrap().0, init.snapshot_id);
    assert!(!state.exists());
    assert_eq!(lex.scan().unwrap().languages, ["python", "ruby"]);
    assert!(lex.scan().unwrap().changed.is_empty());
}

#[test]
fn selective_rebuild_leaves_skipped_edits_pending_in_source_inventory() {
    let root = TestDirectory::new("rebuild-mirror");
    let repo = root.path.join("repo");
    let path = "source/lib [test].py";
    write(&repo, path, "value = 1\n");
    write(&repo, "main.rb", "value = 2\n");
    let modified = SystemTime::now() - Duration::from_secs(30);
    set_mtime(&repo.join(path), modified);
    set_mtime(&repo.join("main.rb"), modified);
    let mut host = AdapterHost::new(root.path.join("adapters"));
    host.register("python", Arc::new(FixtureAdapter::new(false)));
    host.register("ruby", Arc::new(FixtureAdapter::new(false)));
    let (engine, _) = Arcana::initialize_with_host(&repo, host).unwrap();

    write(&repo, path, "value = 3\n");
    write(&repo, "main.rb", "value = 4\n");
    set_mtime(&repo.join(path), modified);
    set_mtime(&repo.join("main.rb"), modified);
    let rebuilt = engine.rebuild(&["ruby".into()]).unwrap();
    assert_eq!(rebuilt.languages, ["ruby"]);
    let (_, manifest) = engine.store().current().unwrap();
    let python = manifest.language("python").unwrap().files.as_ref().unwrap();
    let ruby = manifest.language("ruby").unwrap().files.as_ref().unwrap();
    assert_eq!(python[0].content_id, content_id(b"value = 1\n"));
    assert_eq!(ruby[0].content_id, content_id(b"value = 4\n"));
    let scan = engine.scan().unwrap();
    assert_eq!(scan.languages, ["python"]);
    assert_eq!(scan.changed.len(), 1);
    assert_eq!(scan.changed[0].new, path);
    assert!(engine.scan().unwrap().changed.is_empty());
}

#[test]
fn rebuild_rejects_disabled_explicit_language() {
    let root = TestDirectory::new("rebuild-disabled");
    let repository = root.path.join("repository");
    let adapters = root.path.join("adapters");
    write(&repository, "main.py", "value = 1\n");
    write(&repository, "main.rb", "value = 1\n");
    write(&adapters, "python/adapter.py", "version = 1\n");
    write(&adapters, "ruby/adapter.rb", "version = 1\n");

    let python = Arc::new(FixtureAdapter::new(false));
    let ruby = Arc::new(FixtureAdapter::new(false));
    let mut host = AdapterHost::new(&adapters);
    host.register("python", python);
    host.register("ruby", ruby);

    let enabled = vec!["python".to_owned()];
    let (lexicon, _) =
        Arcana::initialize_with_host_and_languages(&repository, host, &enabled).unwrap();

    let error = lexicon.rebuild(&["ruby".to_owned()]).unwrap_err();
    assert!(error.to_string().contains("disabled"));
}
