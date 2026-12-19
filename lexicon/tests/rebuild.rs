mod support;

use std::sync::Arc;

use lexicon::{AdapterHost, Lexicon, ScanEngine, StateRepository, Store};

use support::TestDirectory;
use support::scan_adapter::{FixtureAdapter, write};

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

    let (lexicon, _) = Lexicon::initialize_with_host(&repository, host).unwrap();
    python.requests.lock().unwrap().clear();
    ruby.requests.lock().unwrap().clear();

    let report = lexicon.rebuild(&[]).unwrap();
    assert_eq!(report.languages, vec!["python", "ruby"]);
    assert_eq!(*python.requests.lock().unwrap(), vec![false]);
    assert_eq!(*ruby.requests.lock().unwrap(), vec![false]);
    assert!(!report.snapshot_id.is_empty());
}

#[test]
fn selective_rebuild_preserves_project_config_and_renames() {
    let root = TestDirectory::new("rebuild-config");
    let repo = root.path.join("repo");
    write(&repo, "main.py", "value = 1\n");
    write(&repo, "main.rb", "value = 2\n");
    write(&repo, "pyproject.toml", "[project]\nname = 'old'\n");
    let mut host = AdapterHost::new(root.path.join("adapters"));
    host.register("python", Arc::new(lexicon::adapters::python::PythonAdapter));
    host.register("ruby", Arc::new(FixtureAdapter::new(false)));
    let (lex, _) = Lexicon::initialize_with_host(&repo, host).unwrap();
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
    let (lex, init) = Lexicon::initialize_with_host(&repo, host).unwrap();
    let state = lex.state_root().join("source-state-v1");
    std::fs::remove_file(&state).unwrap();
    write(&repo, "main.py", "value = 111\n");
    let err = lex.rebuild(&["ruby".into()]).unwrap_err();
    assert!(err.to_string().contains("lexicon scan"));
    assert_eq!(lex.store().current().unwrap().0, init.snapshot_id);
    assert!(!state.exists());
    assert_eq!(lex.scan().unwrap().languages, ["python", "ruby"]);
    assert!(lex.scan().unwrap().changed.is_empty());
}

#[test]
fn selective_rebuild_leaves_skipped_edits_pending_in_legacy_mirror() {
    let root = TestDirectory::new("rebuild-mirror");
    let repo = root.path.join("repo");
    let path = "source/lib [test].py";
    write(&repo, path, "value = 1\n");
    write(&repo, "main.rb", "value = 2\n");
    let mut host = AdapterHost::new(root.path.join("adapters"));
    host.register("python", Arc::new(FixtureAdapter::new(false)));
    host.register("ruby", Arc::new(FixtureAdapter::new(false)));
    let git = StateRepository::ensure(root.path.join("state")).unwrap();
    let engine = ScanEngine::new(
        &repo,
        git,
        Store::new(root.path.join("store")),
        host,
        vec![],
    );
    engine.scan().unwrap();

    write(&repo, path, "value = 111\n");
    write(&repo, "main.rb", "value = 222\n");
    let rebuilt = engine.rebuild(&["ruby".into()]).unwrap();
    assert_eq!(rebuilt.languages, ["ruby"]);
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
        Lexicon::initialize_with_host_and_languages(&repository, host, &enabled).unwrap();

    let error = lexicon.rebuild(&["ruby".to_owned()]).unwrap_err();
    assert!(error.to_string().contains("disabled"));
}
