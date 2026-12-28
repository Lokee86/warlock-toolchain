#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arcana::managed::{Arcana, doctor};
use arcana_index::adapters::python::PythonAdapter;
use arcana_index::{AdapterHost, FactRecord};
use support::TestDirectory;

#[cfg(unix)]
#[test]
fn enabling_rust_revalidates_manifest_aliases_on_unrelated_watch_events() {
    let root = TestDirectory::new("enable-rust");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();
    for name in ["fixtures/bad/crate", r"fixtures/bad\crate"] {
        let dir = repo.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Cargo.toml"), "invalid").unwrap();
    }
    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    // No Python facts are needed in the baseline. Creating the first Python
    // file triggers the unrelated event without asking Python to index a
    // directory whose name is invalid in a fact path.
    Arcana::initialize_with_host_and_languages(&repo, host, &["python".into()]).unwrap();
    write(&repo, "app.py", "answer = 42\n");
    arcana::managed::update_enabled_languages(&repo, &["python".into(), "rust".into()]).unwrap();
    let lex = Arcana::open(&repo).unwrap();
    let err = lex.scan_paths(&["app.py".into()]).unwrap_err();
    assert!(
        err.to_string().contains("ambiguous Cargo manifest"),
        "{err}"
    );
}

#[test]
fn direct_scan_never_creates_mirror_and_tracks_modify_add_rename_delete() {
    let root = TestDirectory::new("source-state-direct-scan");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();

    write(&repo, "pkg/__init__.py", "from .worker import run\n");
    write(&repo, "pkg/worker.py", "def run():\n    return 1\n");

    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    let languages = vec!["python".to_owned()];

    let (lex, init_report) =
        Arcana::initialize_with_host_and_languages(&repo, host, &languages).unwrap();
    assert_eq!(init_report.languages, vec!["python"]);
    assert!(
        lex.state_root().join("source-state-v1").is_file(),
        "mirror-free init must persist .warlock/arcana/v2/source-state-v1"
    );
    assert!(
        !lex.state_root().join("repo").exists(),
        "mirror-free init must not create .lexicon/repo/"
    );
    assert!(!lex.state_root().join("repo").exists());

    // No-op scan should keep identical snapshot and skip adapters.
    let noop = lex.scan().unwrap();
    assert_eq!(noop.snapshot_id, init_report.snapshot_id);
    assert!(noop.languages.is_empty());
    assert!(noop.changed.is_empty());

    // Modify existing file + add a new file.
    write(
        &repo,
        "pkg/worker.py",
        "def run():\n    return 2\n\ndef extra():\n    return 3\n",
    );
    write(&repo, "pkg/helper.py", "def help_me():\n    return 4\n");

    let modified = lex.scan().unwrap();
    assert_ne!(modified.snapshot_id, init_report.snapshot_id);
    assert_eq!(modified.languages, vec!["python"]);
    assert!(!lex.state_root().join("repo").exists());

    let records = load_python_records(&lex);
    assert!(has_node(&records, "pkg.worker.extra"));
    assert!(has_node(&records, "pkg.helper.help_me"));

    // Rename pkg/helper.py -> pkg/renamed_helper.py (identical bytes -> R100).
    fs::rename(
        repo.join("pkg/helper.py"),
        repo.join("pkg/renamed_helper.py"),
    )
    .unwrap();
    let renamed = lex.scan().unwrap();
    assert_ne!(renamed.snapshot_id, modified.snapshot_id);
    assert!(
        renamed
            .changed
            .iter()
            .any(|change| change.status == "R100" && change.new == "pkg/renamed_helper.py")
    );
    let records = load_python_records(&lex);
    assert!(!has_node(&records, "pkg.helper.help_me"));
    assert!(has_node(&records, "pkg.renamed_helper.help_me"));

    // Delete renamed file.
    fs::remove_file(repo.join("pkg/renamed_helper.py")).unwrap();
    let deleted = lex.scan().unwrap();
    assert_ne!(deleted.snapshot_id, renamed.snapshot_id);
    let records = load_python_records(&lex);
    assert!(!has_node(&records, "pkg.renamed_helper.help_me"));
    assert!(!lex.state_root().join("repo").exists());
}

#[test]
fn selective_rebuild_keeps_skipped_edits_pending_until_scan() {
    let root = TestDirectory::new("rebuild-pending");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    write(&repo, "app.py", "def before(): return 1\n");
    write(&repo, "main.rb", "value = 1\n");
    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    host.register(
        "ruby",
        Arc::new(support::scan_adapter::FixtureAdapter::new(false)),
    );
    let (lex, _) = Arcana::initialize_with_host(&repo, host).unwrap();

    write(&repo, "app.py", "def after_rename(): return 22\n");
    write(&repo, "main.rb", "value = 222\n");
    let rebuilt = lex.rebuild(&["ruby".into()]).unwrap();
    assert_eq!(rebuilt.languages, ["ruby"]);
    assert!(has_node(&load_python_records(&lex), "app.before"));

    let scan = lex.scan().unwrap();
    assert_eq!(scan.languages, ["python"]);
    assert_eq!(scan.changed.len(), 1);
    assert_eq!(scan.changed[0].new, "app.py");
    let records = load_python_records(&lex);
    assert!(has_node(&records, "app.after_rename"));
    assert!(!has_node(&records, "app.before"));
    assert_eq!(lex.scan().unwrap().snapshot_id, scan.snapshot_id);
}

#[test]
fn direct_scan_tracks_pyproject_semantic_config_and_watch_paths() {
    let root = TestDirectory::new("source-state-pyproject-watch");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();

    write(&repo, "pyproject.toml", "[project]\nname = \"demo\"\n");
    write(&repo, "app.py", "def main():\n    return 1\n");

    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    let languages = vec!["python".to_owned()];

    let (lex, init_report) =
        Arcana::initialize_with_host_and_languages(&repo, host, &languages).unwrap();

    // Watch-mode scan_paths updates a single modified file cleanly.
    write(
        &repo,
        "app.py",
        "def main():\n    return 1\n\ndef watch_added():\n    return 2\n",
    );
    let watch_report = lex.scan_paths(&[PathBuf::from("app.py")]).unwrap();
    assert_ne!(watch_report.snapshot_id, init_report.snapshot_id);
    assert!(has_node(&load_python_records(&lex), "app.watch_added"));

    // Editing pyproject.toml changes the semantic config fingerprint and triggers re-scan.
    write(
        &repo,
        "pyproject.toml",
        "[project]\nname = \"demo\"\ndependencies = [\"requests>=2.0\"]\n",
    );
    let config_report = lex.scan().unwrap();
    assert_ne!(config_report.snapshot_id, watch_report.snapshot_id);
    assert_eq!(config_report.languages, vec!["python"]);
}

#[test]
fn doctor_verifies_source_state_and_fails_closed_on_corruption() {
    let root = TestDirectory::new("source-state-doctor");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();

    write(&repo, "app.py", "def run():\n    return 1\n");

    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    let languages = vec!["python".to_owned()];
    let (lex, _) = Arcana::initialize_with_host_and_languages(&repo, host, &languages).unwrap();

    let healthy = doctor(&repo).unwrap();
    assert!(
        healthy.is_healthy(),
        "expected healthy doctor report: {:?}",
        healthy.failures().collect::<Vec<_>>()
    );

    // Corrupt .warlock/arcana/v2/source-state-v1 and verify doctor catches it.
    fs::write(lex.state_root().join("source-state-v1"), b"BADMAGIC").unwrap();
    let corrupted = doctor(&repo).unwrap();
    assert!(
        !corrupted.is_healthy(),
        "doctor must fail closed when source-state-v1 is corrupted"
    );
}

#[test]
fn direct_scan_paths_enforces_boundaries_filters_unsupported_and_prunes_deleted_dirs() {
    let root = TestDirectory::new("source-state-scan-paths-hardening");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();

    write(&root.path, "outside.py", "def leaked():\n    return 0\n");
    write(&repo, "pkg/__init__.py", "");
    write(&repo, "pkg/mod_a.py", "def mod_a():\n    return 1\n");
    write(&repo, "README.md", "# readme\n");

    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    let languages = vec!["python".to_owned()];

    let (lex, init_report) =
        Arcana::initialize_with_host_and_languages(&repo, host, &languages).unwrap();

    // Relative path traversal outside repository root must fail closed.
    let escape_err = lex
        .scan_paths(&[PathBuf::from("../outside.py")])
        .unwrap_err();
    assert!(
        escape_err.to_string().contains("outside repository"),
        "expected outside-repository error, got: {escape_err}"
    );

    // Unsupported files passed to scan_paths must not pollute source-state-v1 or republish.
    let readme_report = lex.scan_paths(&[PathBuf::from("README.md")]).unwrap();
    assert_eq!(readme_report.snapshot_id, init_report.snapshot_id);
    assert!(readme_report.changed.is_empty());

    // Deleting a directory and notifying scan_paths with that directory path must remove
    // all nested file entries from the snapshot.
    fs::remove_dir_all(repo.join("pkg")).unwrap();
    let deleted_dir = lex.scan_paths(&[PathBuf::from("pkg")]).unwrap();
    assert_ne!(deleted_dir.snapshot_id, init_report.snapshot_id);
    let (_, manifest) = lex.store().current().unwrap();
    assert!(
        manifest.language("python").is_none(),
        "deleted pkg/ directory should remove all python files from manifest"
    );
}

fn load_python_records(lex: &Arcana) -> Vec<FactRecord> {
    let (_, manifest) = lex.store().current().unwrap();
    let entry = manifest.language("python").unwrap();
    let mut records = Vec::new();
    for file in entry.files.as_deref().unwrap_or_default() {
        let loaded = lex.store().load_object(&file.object_id).unwrap();
        records.extend(loaded.records);
    }
    if !entry.shared_object_id.is_empty() {
        let loaded = lex.store().load_object(&entry.shared_object_id).unwrap();
        records.extend(loaded.records);
    }
    records
}

fn has_node(records: &[FactRecord], qname: &str) -> bool {
    records.iter().any(|record| match record {
        FactRecord::Node(node) => node.qualified_name == qname,
        _ => false,
    })
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[test]
fn watch_preserves_same_stamp_edit_during_ignore_reload() {
    use arcana::managed::{WatchNotice, WatchOptions, WatchSource, WatchStop};
    use std::time::{Duration, SystemTime};

    let root = TestDirectory::new("watch-ignore-reload");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();
    write(&repo, "app.py", "def old():\n    return 1\n");
    #[cfg(unix)]
    let repo = fs::canonicalize(repo).unwrap();
    let mtime = SystemTime::now() - Duration::from_secs(30);
    let restore_mtime = || {
        fs::OpenOptions::new()
            .write(true)
            .open(repo.join("app.py"))
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    };
    restore_mtime();
    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, host, &["python".into()]).unwrap();

    let stop = WatchStop::default();
    lex.watch(
        WatchOptions {
            debounce: Duration::from_millis(250),
            reconcile: Duration::from_secs(10),
        },
        &stop,
        |notice| match notice {
            WatchNotice::Scan {
                source: WatchSource::Startup,
                ..
            } => {
                write(&repo, "app.py", "def new():\n    return 1\n");
                restore_mtime();
                write(&repo, ".lexiconignore", "unused/\n");
            }
            WatchNotice::Scan {
                source: WatchSource::Watch,
                ..
            } => stop.stop(),
            other => panic!("unexpected watch result {other:?}"),
        },
    )
    .unwrap();
    assert!(has_node(&load_python_records(&lex), "app.new"));
    lex.scan().unwrap();
    assert!(has_node(&load_python_records(&lex), "app.new"));
}

#[test]
fn scan_paths_validates_before_recovering_the_source_state() {
    let root = TestDirectory::new("scan-recovery");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();
    write(&repo, "app.py", "def old():\n    return 1\n");
    write(&root.path, "outside.py", "x = 1\n");
    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(PythonAdapter));
    let (lex, initial) =
        Arcana::initialize_with_host_and_languages(&repo, host, &["python".into()]).unwrap();
    let state = lex.state_root().join("source-state-v1");
    let saved = fs::read(&state).unwrap();
    write(&repo, "app.py", "def new():\n    return 1\n");

    for contents in [Some(b"truncated".as_slice()), None] {
        if let Some(bytes) = contents {
            fs::write(&state, bytes).unwrap();
        } else {
            fs::remove_file(&state).unwrap();
        }
        let err = lex
            .scan_paths(&[".".into(), "../outside.py".into()])
            .unwrap_err();
        assert!(err.to_string().contains("outside repository"), "{err}");
        assert_eq!(fs::read(&state).ok().as_deref(), contents);
        assert_eq!(lex.store().current().unwrap().0, initial.snapshot_id);
    }

    let recovered = lex.scan_paths(&["app.py".into()]).unwrap();
    assert_ne!(recovered.snapshot_id, initial.snapshot_id);
    assert!(has_node(&load_python_records(&lex), "app.new"));

    // Even a decodable state must agree with the published manifest.
    fs::write(&state, &saved).unwrap();
    let err = lex.scan_paths(&[root.path.join("outside.py")]).unwrap_err();
    assert!(err.to_string().contains("outside repository"), "{err}");
    assert_eq!(fs::read(&state).unwrap(), saved);
    assert_eq!(
        lex.scan_paths(&["app.py".into()]).unwrap().snapshot_id,
        recovered.snapshot_id
    );
}
