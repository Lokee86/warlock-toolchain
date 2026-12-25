use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use super::cli::{self, Command, StatusCommand};
use super::cli_status::run_status;
use super::snapshot::SnapshotManifest;

#[test]
fn status_reports_missing_and_initialized_states() {
    let directory = TestDirectory::new();
    let missing = directory.path.join("missing");

    let command = StatusCommand {
        state: missing.clone(),
        json: false,
    };
    let output = run_status(&command).unwrap();
    assert!(output.contains("initialized=false"));
    assert!(output.contains("synced=false"));

    let state = directory.path.join("state");
    fs::create_dir_all(state.join("snapshots")).unwrap();
    let command = StatusCommand {
        state: state.clone(),
        json: true,
    };
    let output = run_status(&command).unwrap();
    let report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(report["initialized"], true);
    assert_eq!(report["synced"], false);
    assert_eq!(report["lexicon_snapshot_id"], Value::Null);
}

#[test]
fn status_reports_current_snapshot_and_warnings() {
    let directory = TestDirectory::new();
    let state = directory.path.join("state");
    let digest = "a".repeat(64);
    let snapshot = state.join("snapshots").join(&digest);
    fs::create_dir_all(&snapshot).unwrap();
    let manifest = SnapshotManifest {
        snapshot_id: 7,
        created_unix_seconds: 0,
        node_count: 1,
        base_edge_count: 0,
        visible_edge_count: 0,
        base_dataset_checksum: 0,
        overlay_checksum: 0,
        visible_dataset_checksum: 0,
        base_file: PathBuf::from("repository.store"),
        overlay_file: None,
    };
    fs::write(snapshot.join("graph.manifest"), manifest.encode().unwrap()).unwrap();
    fs::write(
        snapshot.join("compatibility.warnings"),
        "first warning\nsecond warning\n",
    )
    .unwrap();
    fs::write(state.join("CURRENT"), format!("sha256:{digest}\n")).unwrap();

    let command = StatusCommand {
        state: state.clone(),
        json: false,
    };
    let output = run_status(&command).unwrap();
    assert!(output.contains("synced=true"));
    assert!(output.contains("generation=0000000000000007"));
    assert!(output.contains(&format!("lexicon-snapshot=sha256:{digest}")));
    assert!(output.contains("compatibility-warnings=2"));

    let command = StatusCommand { state, json: true };
    let output = run_status(&command).unwrap();
    let report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(report["synced"], true);
    assert_eq!(report["generation"], "0000000000000007");
    assert_eq!(report["compatibility_warnings"], 2);
}

#[test]
fn parses_sync_repo_and_status_arguments() {
    let directory = TestDirectory::new();
    let repo = directory.path.join("repo");
    fs::create_dir_all(repo.join(".warlock/lexicon")).unwrap();

    let command = cli::parse([
        "sync".to_owned(),
        "--repo".to_owned(),
        repo.display().to_string(),
        "--register".to_owned(),
    ])
    .expect("sync --repo should parse");
    let Command::Sync(command) = command else {
        panic!("wrong command")
    };
    assert_eq!(command.lexicon, repo.join(".warlock/lexicon"));
    assert_eq!(command.state, repo.join(".warlock/arcana"));
    assert!(command.register);

    let command = cli::parse([
        "sync".to_owned(),
        "--repo".to_owned(),
        repo.display().to_string(),
        "--state".to_owned(),
        "explicit-state".to_owned(),
    ])
    .expect("sync --repo --state should parse");
    let Command::Sync(command) = command else {
        panic!("wrong command")
    };
    assert_eq!(command.lexicon, repo.join(".warlock/lexicon"));
    assert_eq!(command.state, PathBuf::from("explicit-state"));

    let command = cli::parse([
        "status".to_owned(),
        "--repo".to_owned(),
        repo.display().to_string(),
        "--json".to_owned(),
    ])
    .expect("status --repo --json should parse");
    let Command::Status(command) = command else {
        panic!("wrong command")
    };
    assert_eq!(command.state, repo.join(".warlock/arcana"));
    assert!(command.json);

    let command = cli::parse(["status".to_owned(), "--state".to_owned(), "s".to_owned()])
        .expect("status --state should parse");
    let Command::Status(command) = command else {
        panic!("wrong command")
    };
    assert_eq!(command.state, PathBuf::from("s"));
    assert!(!command.json);

    assert!(cli::parse(["status".to_owned(), "--bogus".to_owned()]).is_err());
}

struct TestDirectory {
    path: PathBuf,
}

impl TestDirectory {
    fn new() -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "arcana-status-test-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self { path }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
