mod support;

use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arcana_index::{
    AdapterHost, IndexBuilder, SnapshotLookup, Store, adapters::csharp::CSharpAdapter, content_id,
    node_id,
};
use serde_json::json;
use support::{TestDirectory, scan_adapter::write};

const SOURCE: &str = "class Probe {}";

#[test]
fn replaced_frontend_invalidates_semantics_once() {
    let root = TestDirectory::new("frontend-freshness");
    let repository = root.path.join("repo");
    let adapter_dir = root.path.join("frontend");
    write(&repository, "Probe.cs", SOURCE);
    let executable = write_helper(&adapter_dir, "Alpha");
    let before = fs::metadata(&executable).unwrap();
    let mut host = AdapterHost::new(&adapter_dir);
    host.register(
        "csharp",
        Arc::new(CSharpAdapter::with_executable(&executable)),
    );
    let mut store = Store::new(root.path.join("index"));

    let first = scan(&repository, &store, &host);
    store = store.selected(&first).unwrap();
    assert!(has_symbol(&store, &first, "Alpha"));

    write_helper(&adapter_dir, "Bravo");
    File::options()
        .write(true)
        .open(&executable)
        .unwrap()
        .set_times(FileTimes::new().set_modified(before.modified().unwrap()))
        .unwrap();
    assert_eq!(fs::metadata(&executable).unwrap().len(), before.len());

    let next = scan(&repository, &store, &host);
    assert_ne!(first, next);
    store = store.selected(&next).unwrap();
    assert!(has_symbol(&store, &next, "Bravo"));
    assert!(!has_symbol(&store, &next, "Alpha"));

    let unchanged = scan(&repository, &store, &host);
    assert_eq!(next, unchanged);
    assert_eq!(
        fs::read_to_string(adapter_dir.join("calls.txt"))
            .unwrap()
            .lines()
            .count(),
        2
    );

    let prepared = IndexBuilder {
        repository: &repository,
        store: &store,
        host: &host,
        enabled_languages: &["csharp".into()],
    }
    .prepare(None, None, &|| false)
    .unwrap()
    .unwrap();
    assert_eq!(prepared.snapshot_id, next);
    write_helper(&adapter_dir, "Charlie");
    let error = prepared.confirm_frontends(&host).unwrap_err().to_string();
    assert!(
        error.contains("csharp adapter changed during analysis"),
        "{error}"
    );
}

#[test]
fn cancelled_frontend_leaves_the_selected_snapshot_and_stops_descendants() {
    let root = TestDirectory::new("frontend-cancellation");
    let repository = root.path.join("repo");
    let adapter_dir = root.path.join("frontend");
    write(&repository, "Probe.cs", SOURCE);
    let executable = write_helper(&adapter_dir, "Alpha");
    let mut host = AdapterHost::new(&adapter_dir);
    host.register(
        "csharp",
        Arc::new(CSharpAdapter::with_executable(&executable)),
    );
    let store = Store::new(root.path.join("index"));
    let first = scan(&repository, &store, &host);
    let store = store.selected(&first).unwrap();
    let inventory = store
        .root()
        .join(arcana_index::repository::SOURCE_STATE_FILE);
    let original = fs::read(&inventory).unwrap();

    fs::write(&executable, HANGING_HELPER).unwrap();
    let started = adapter_dir.join("started");
    let deadline = Instant::now() + Duration::from_secs(10);
    let prepared = IndexBuilder {
        repository: &repository,
        store: &store,
        host: &host,
        enabled_languages: &["csharp".into()],
    }
    .prepare(None, None, &|| {
        started.exists() || Instant::now() >= deadline
    })
    .unwrap();
    assert!(started.exists(), "descendant did not start");
    assert!(prepared.is_none());
    assert_eq!(store.current().unwrap().0, first);
    assert_eq!(fs::read(inventory).unwrap(), original);

    // The descendant would write this file after its own bounded wait.
    std::thread::sleep(Duration::from_millis(2200));
    assert!(!adapter_dir.join("finished").exists());
}

#[cfg(windows)]
const HANGING_HELPER: &str = concat!(
    "@echo off\r\n",
    "set \"LEXICON_TEST_HELPER_DIR=%~dp0\"\r\n",
    "\"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoProfile -NonInteractive -Command ",
    "\"$dir = $env:LEXICON_TEST_HELPER_DIR; Set-Content (Join-Path $dir started) started; ",
    "Start-Sleep -Seconds 2; Set-Content (Join-Path $dir finished) finished\"\r\n",
);

#[cfg(unix)]
const HANGING_HELPER: &str = concat!(
    "#!/bin/sh\n",
    "root=$(dirname \"$0\")\n",
    "/bin/sh -c 'touch \"$1/started\"; sleep 2; touch \"$1/finished\"' helper \"$root\"\n",
);

fn scan(repository: &Path, store: &Store, host: &AdapterHost) -> String {
    let prepared = IndexBuilder {
        repository,
        store,
        host,
        enabled_languages: &["csharp".into()],
    }
    .prepare(None, None, &|| false)
    .unwrap()
    .unwrap();
    assert!(prepared.changed.is_empty(), "source did not change");
    prepared.confirm_inputs(repository, store.root()).unwrap();
    prepared.confirm_frontends(host).unwrap();
    prepared.snapshot_id
}

fn has_symbol(store: &Store, snapshot: &str, name: &str) -> bool {
    SnapshotLookup::load_nodes(store, snapshot)
        .unwrap()
        .find(name, 8)
        .iter()
        .any(|record| record.node.name == name)
}

fn write_helper(root: &Path, name: &str) -> PathBuf {
    let file = node_id("csharp", "file", "Probe.cs");
    let symbol = node_id("csharp", "type", name);
    let records = [
        json!({
            "record": "lexicon", "schema_version": 1, "adapter_version": "fixture",
            "language": "csharp", "repository": "repo", "mode": "full"
        }),
        json!({
            "record": "node", "kind": "file", "id": file, "name": "Probe.cs",
            "qualified_name": "Probe.cs", "path": "Probe.cs", "owner": "Probe.cs",
            "content_id": content_id(SOURCE.as_bytes())
        }),
        json!({
            "record": "node", "kind": "type", "id": symbol, "name": name,
            "qualified_name": name, "path": "Probe.cs", "owner": "Probe.cs"
        }),
        json!({
            "record": "edge", "source": file, "target": symbol,
            "relation": "defines", "owner": "Probe.cs"
        }),
    ];
    let stream: String = records.iter().map(|record| format!("{record}\n")).collect();
    write(root, &format!("{name}.jsonl"), &stream);

    #[cfg(windows)]
    let (file, script) = (
        "helper.cmd",
        format!("@echo off\r\necho call >>\"%~dp0calls.txt\"\r\ntype \"%~dp0{name}.jsonl\"\r\n"),
    );
    #[cfg(unix)]
    let (file, script) = (
        "helper",
        format!(
            "#!/bin/sh\nroot=$(dirname \"$0\")\necho call >>\"$root/calls.txt\"\ncat \"$root/{name}.jsonl\"\n"
        ),
    );
    let executable = root.join(file);
    write(root, file, &script);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
    }
    executable
}
