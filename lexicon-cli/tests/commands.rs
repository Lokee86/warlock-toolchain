use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lexicon::{
    ConsumerDefinition, LanguageEntry, SnapshotManifest, Store, add_consumer_definition,
    load_consumer_definition, save_config, state_root,
};
use lexicon_cli::run;

#[test]
fn status_languages_and_consumer_registry_match_host_contract() {
    let fixture = Fixture::new("cli-status");

    let (code, stdout, stderr) = invoke(["status", "--repo", fixture.repository.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains(&format!(
        "repository root: {}",
        fixture.repository.canonicalize().unwrap().display()
    )));
    assert!(stdout.contains("current snapshot ID: sha256:"));
    assert!(stdout.contains("detected languages: go, python"));
    assert!(stdout.contains("enabled languages: all"));
    assert!(stdout.contains("registered consumer names: alpha"));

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
fn nested_help_does_not_register_a_consumer() {
    let fixture = Fixture::new("cli-help");
    let result = Command::new(env!("CARGO_BIN_EXE_lexicon"))
        .current_dir(&fixture.repository)
        .args([
            "consumer",
            "add",
            "--repo",
            ".",
            "--name",
            "beta",
            "--command",
            "program",
            "--help",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    let usage = String::from_utf8(result.stdout).unwrap();
    assert!(usage.contains("Usage: lexicon consumer add"));
    assert!(usage.contains("--timeout"));
    assert!(
        !state_root(&fixture.repository)
            .join("consumers/beta.json")
            .exists()
    );
}

#[test]
fn global_flags_preserve_literal_consumer_arguments() {
    let fixture = Fixture::new("cli-verbosity");
    let result = Command::new(env!("CARGO_BIN_EXE_lexicon"))
        .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
        .current_dir(&fixture.repository)
        .args([
            "-vv",
            "consumer",
            "add",
            "--repo",
            ".",
            "--name",
            "beta",
            "--command",
            "program",
            "--arg",
            "--help",
            "--arg",
            "-v",
            "--arg",
            "sensitive-argument",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    let definition =
        load_consumer_definition(&state_root(&fixture.repository).join("consumers/beta.json"))
            .unwrap();
    assert_eq!(definition.args, ["--help", "-v", "sensitive-argument"]);
    let log = String::from_utf8(result.stderr).unwrap();
    assert!(log.contains("argument count=3"));
    assert!(!log.contains("sensitive-argument"));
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
    assert_eq!(stdout, "would delete 0 snapshots and 0 objects\n");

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
        store
            .publish(&SnapshotManifest {
                version: 1,
                state_commit: "state-commit".into(),
                languages: Some(vec![language("python"), language("go")]),
            })
            .unwrap();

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
        adapter_version: String::new(),
        adapter_fingerprint: String::new(),
        schema_version: 0,
        repository: String::new(),
        analysis_config_id: String::new(),
        shared_object_id: String::new(),
        dependency_index_id: String::new(),
        files: Some(Vec::new()),
    }
}

#[test]
fn bundled_tools_are_excluded_from_repeat_rust_scans() {
    check_repeat_rust_scans(None, ".warlock/tools/adapters/rust");
}

#[test]
fn custom_local_state_is_excluded_from_repeat_rust_scans() {
    check_repeat_rust_scans(Some(".local-index"), ".local-index/zzz");
}

fn check_repeat_rust_scans(state: Option<&str>, tools: &str) {
    let repo = TestDir::new("repeat-rust-scan");
    let state_dir = repo.path().join(state.unwrap_or(".warlock/lexicon"));
    let tools_dir = repo.path().join(tools);
    fs::create_dir_all(&tools_dir).unwrap();
    fs::write(tools_dir.join("Cargo.toml"), "[workspace]\n").unwrap();
    fs::create_dir_all(repo.path().join("src")).unwrap();
    fs::write(
        repo.path().join("Cargo.toml"),
        "[package]\nname='fixture'\nversion='0.1.0'\n",
    )
    .unwrap();
    let entry = repo.path().join("src/lib.rs");
    fs::write(&entry, "pub fn first() {}").unwrap();
    let run = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_lexicon"));
        command
            .current_dir(repo.path())
            .env_remove("LEXICON_ADAPTERS")
            .env_remove("LEXICON_STATE_DIR");
        if let Some(state) = state {
            command.env("LEXICON_STATE_DIR", state);
        }
        let output = command.args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run(&["init", "--languages", "rust"]);
    let current = state_dir.join("CURRENT");
    let first = fs::read(&current).unwrap();
    run(&["scan"]);
    assert_eq!(first, fs::read(&current).unwrap());
    fs::write(&entry, "pub fn after_change() {}").unwrap();
    run(&["scan"]);
    let after = fs::read(&current).unwrap();
    assert_ne!(first, after);
    let scope = state_dir
        .join("tmp/scopes/rust")
        .join(repo.path().file_name().unwrap());
    assert_eq!(
        fs::read(scope.join("src/lib.rs")).unwrap(),
        fs::read(entry).unwrap()
    );
    assert!(scope.join("Cargo.toml").is_file());
    assert!(!scope.join(state.unwrap_or(".warlock")).exists());
    run(&["scan"]);
    assert_eq!(after, fs::read(current).unwrap());
    run(&["doctor"]);
}

#[test]
fn nested_configuration_requires_repo_before_implicit_execution() {
    let dir = TestDir::new("competing-roots");
    let outer = dir.path();
    let inner = outer.join("src");
    fs::create_dir_all(inner.join(".warlock/lexicon")).unwrap();
    for state in [outer.join(".lexicon"), inner.join(".lexicon")] {
        fs::create_dir_all(&state).unwrap();
        fs::write(state.join("config.json"), "{}").unwrap();
    }
    for command in ["scan", "init", "demon", "rebuild"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_lexicon"))
            .current_dir(&inner)
            .env_remove("LEXICON_STATE_DIR")
            .env_remove("LEXICON_ADAPTERS")
            .arg(command)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("multiple configured repository roots") && stderr.contains("--repo"),
            "{command}: {stderr}"
        );
    }
    assert!(!inner.join(".warlock/lexicon/LOCK").exists());
}

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "lexicon-cli-{name}-{}-{}",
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
fn diagnostic_flags_are_distinct_from_option_values() {
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_lexicon"))
            .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
            .args(args)
            .output()
            .unwrap()
    };
    let failure = run(&["status", "--repo", "--json"]);
    assert_eq!(failure.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&failure.stderr).starts_with("resolve repository"));
    for args in [
        ["init", "repo", "--json", "--invalid"],
        ["find", "term", "--json=false", "--invalid"],
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(!output.stderr.starts_with(b"{"));
    }
    for flag in ["--json=true", "-json=1", "--json=T"] {
        let output = run(&["find", "term", flag, "--invalid"]);
        assert_eq!(output.status.code(), Some(2));
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["exit_code"], 2);
    }
    let positional = run(&["find", "repo", "--json", "--invalid"]);
    let error: serde_json::Value = serde_json::from_slice(&positional.stderr).unwrap();
    assert_eq!(error["exit_code"], 2);
    let leading = run(&["--json"]);
    let diagnostic: serde_json::Value = serde_json::from_slice(&leading.stderr).unwrap();
    assert_eq!(diagnostic["exit_code"], 2);
    assert!(diagnostic.get("command").is_none());
}
