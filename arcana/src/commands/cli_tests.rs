use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::run;
use crate::managed::{
    ConsumerDefinition, LanguageEntry, SnapshotManifest, Store, add_consumer_definition,
    load_consumer_definition, save_config, state_root,
};
use warlock_cli_support::Output;

#[test]
fn status_languages_and_consumer_registry_match_host_contract() {
    let fixture = Fixture::new("cli-status");

    let source = crate::cli_status::run_status(&crate::cli::StatusCommand {
        repo: fixture.repository.clone(),
        state: state_root(&fixture.repository),
        json: true,
    })
    .unwrap();
    let status: serde_json::Value = serde_json::from_str(&source).unwrap();
    assert_eq!(status["initialized"], true);
    assert!(
        status["snapshot_id"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(status["generation"].is_string());
    assert_eq!(
        status["detected_languages"],
        serde_json::json!(["go", "python"])
    );
    assert_eq!(status["registered_consumers"], serde_json::json!(["alpha"]));
    let (code, stdout, stderr) =
        invoke(["languages", "--repo", fixture.repository.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "enabled languages: all\n");

    let (code, stdout, stderr) = invoke([
        "consumer",
        "list",
        "--repo",
        fixture.repository.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "alpha\n");
}

#[test]
fn consumer_add_and_remove_use_library_registry() {
    let fixture = Fixture::new("cli-consumer");

    let (code, stdout, stderr) = invoke([
        "consumer",
        "add",
        "--repo",
        fixture.repository.to_str().unwrap(),
        "--name",
        "beta",
        "--command",
        "example-consumer",
        "--arg",
        "sync",
        "--timeout",
        "2s",
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "registered consumer: beta\n");

    let definition = load_consumer_definition(
        &state_root(&fixture.repository)
            .join("consumers")
            .join("beta.json"),
    )
    .unwrap();
    assert_eq!(definition.command, "example-consumer");
    assert_eq!(definition.args, vec!["sync"]);
    assert_eq!(definition.timeout_nanos, 2_000_000_000);

    let (code, stdout, stderr) = invoke([
        "consumer",
        "remove",
        "--repo",
        fixture.repository.to_str().unwrap(),
        "--name",
        "beta",
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "removed consumer: beta\n");
    assert!(
        !state_root(&fixture.repository)
            .join("consumers")
            .join("beta.json")
            .exists()
    );
}

#[test]
fn gc_dry_run_and_required_option_errors_are_host_owned() {
    let fixture = Fixture::new("cli-gc");
    let (code, stdout, stderr) = invoke([
        "gc",
        "--repo",
        fixture.repository.to_str().unwrap(),
        "--dry-run",
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stdout,
        "would delete 0 generations, 0 snapshots and 0 objects\n"
    );

    let (code, _, stderr) = invoke(["export", "--repo", fixture.repository.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(stderr.contains("export requires --output"));

    let (code, _, stderr) = invoke([
        "consumer",
        "add",
        "--repo",
        fixture.repository.to_str().unwrap(),
        "--name",
        "missing-command",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("consumer add requires --name and --command"));
}

#[test]
fn inspect_analyzes_loose_rust_artifacts_as_json() {
    let fixture = Fixture::new("cli-inspect");
    fs::write(
        fixture.repository.join("probe.rs"),
        "pub fn answer() -> u32 { 42 }
",
    )
    .unwrap();

    let (code, stdout, stderr) = invoke([
        "inspect",
        "--repo",
        fixture.repository.to_str().unwrap(),
        "--language",
        "rust",
        "--json",
        "probe.rs",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["schema"], "lexicon.artifact-inspect.v1");
    assert_eq!(report["language"], "rust");
    assert_eq!(report["capabilities"]["effective_exports"], "unknown");
    assert!(
        report["context_notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note
                .as_str()
                .unwrap()
                .contains("synthesized ephemeral Cargo.toml")),
        "expected synthesized-manifest note in {stdout}"
    );
    let names: Vec<_> = report["analysis"]["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|record| record["name"].as_str())
        .collect();
    assert!(
        names.contains(&"answer"),
        "expected function node in {stdout}"
    );
}

#[test]
fn repository_command_stop_is_per_invocation() {
    let root = TestDir::new("cli-cancel");
    let repository = root.path().join("repo");
    let adapters = root.path().join("adapters");
    let state = root.path().join("state");
    fs::create_dir(&repository).unwrap();
    fs::create_dir_all(adapters.join("python")).unwrap();
    fs::write(repository.join("first.py"), "value = 1\n").unwrap();
    let args = [
        "init",
        "--repo",
        repository.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "--adapters",
        adapters.to_str().unwrap(),
        "--languages",
        "python",
    ];
    let stop = crate::managed::WatchStop::default();
    stop.stop();
    let mut output = Vec::new();
    let mut errors = Vec::new();
    let cancelled = super::run_with_stop(
        args.into_iter().map(str::to_owned).collect(),
        &mut output,
        &mut errors,
        &stop,
        Output::default(),
    );
    assert_ne!(cancelled, 0);
    assert!(String::from_utf8(errors).unwrap().contains("cancelled"));
    assert!(!state.join("v2/CURRENT").exists());

    let (code, _, stderr) = invoke(args);
    assert_eq!(code, 0, "{stderr}");
    let (code, _, stderr) = invoke([
        "scan",
        "--repo",
        repository.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{stderr}");
}

fn invoke<const N: usize>(arguments: [&str; N]) -> (i32, String, String) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run(
        arguments.into_iter().map(str::to_owned).collect(),
        &mut stdout,
        &mut stderr,
    );
    (
        code,
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

struct Fixture {
    _root: TestDir,
    repository: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = TestDir::new(name);
        let repository = root.path().join("repository");
        let adapters = root.path().join("adapters");
        fs::create_dir_all(&repository).unwrap();
        fs::create_dir_all(&adapters).unwrap();
        save_config(&repository, &adapters).unwrap();

        let state = state_root(&repository);
        let store = Store::new(&state);
        let snapshot = store
            .prepare(&SnapshotManifest {
                version: 1,
                state_commit: "state-commit".into(),
                languages: Some(vec![language("go"), language("python")]),
            })
            .unwrap();

        crate::publication::publish(store.root(), &snapshot, false, false, || Ok(())).unwrap();
        add_consumer_definition(
            &state,
            "alpha.json",
            &ConsumerDefinition {
                version: 1,
                command: "example".into(),
                args: Vec::new(),
                timeout_nanos: 0,
            },
        )
        .unwrap();

        Self {
            _root: root,
            repository,
        }
    }
}

fn language(name: &str) -> LanguageEntry {
    LanguageEntry {
        language: name.into(),
        adapter_version: "test".into(),
        adapter_fingerprint: String::new(),
        schema_version: 1,
        repository: "repo".into(),
        analysis_config_id: lexicon::content_id(b"config"),
        shared_object_id: String::new(),
        dependency_index_id: String::new(),
        files: Some(Vec::new()),
    }
}

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "arcana-cli-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn quiet_unchanged_scans_keep_diagnostics_without_a_summary() {
    let report = crate::managed::ScanReport {
        changed: vec![],
        languages: vec![],
        snapshot_id: "snapshot".into(),
        generation: "generation".into(),
        mode: "existing".into(),
        warnings: vec!["stored warning".into()],
        fallback: Some("reason".into()),
        cleanup_pending: true,
    };
    let mut stdout = Vec::new();
    super::format::write_scan_report(&mut stdout, &report, true).unwrap();
    assert_eq!(
        stdout,
        b"warning: stored warning\nfallback: reason\ncleanup pending\n"
    );
}
