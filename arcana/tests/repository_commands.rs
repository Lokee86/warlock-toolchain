use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[test]
fn bundled_tools_are_excluded_from_repeat_rust_scans() {
    check_repeat_rust_scans(None, ".warlock/tools/adapters/rust");
}

#[test]
fn custom_external_state_is_excluded_from_repeat_rust_scans() {
    check_repeat_rust_scans(Some("custom-state"), ".warlock/tools/zzz");
}

fn check_repeat_rust_scans(state: Option<&str>, tools: &str) {
    let repo = TestDir::new("repeat-rust-scan");
    let external = TestDir::new("external");
    let base = state.map(|s| external.path().join(s));
    let state_dir = base
        .clone()
        .unwrap_or_else(|| repo.path().join(".warlock/arcana"))
        .join("v2");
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
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_arcana"));
        command
            .current_dir(repo.path())
            .env_remove("LEXICON_ADAPTERS")
            .env_remove("ARCANA_STATE_DIR");
        if let Some(state) = &base {
            command.env("ARCANA_STATE_DIR", state);
        }
        let output = command.args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    run(&["init", "--languages", "rust"]);
    let current = state_dir.join("CURRENT");
    let first = fs::read(&current).unwrap();
    let json = run(&["scan", "--quiet", "--json"]);
    let report: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(report["schema"], "arcana.analysis.v1");
    assert_eq!(report["changed"], 0);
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
    fs::create_dir_all(inner.join(".warlock/arcana/v2")).unwrap();
    for state in [
        outer.join(".warlock/arcana/v2"),
        inner.join(".warlock/arcana/v2"),
    ] {
        fs::create_dir_all(&state).unwrap();
        fs::write(state.join("config.json"), "{}").unwrap();
    }
    for command in ["scan", "init", "watch", "rebuild"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_arcana"))
            .current_dir(&inner)
            .env_remove("ARCANA_STATE_DIR")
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
    assert!(!inner.join(".warlock/arcana/v2/LOCK").exists());
}

#[test]
fn failed_watch_startup_does_not_announce_readiness() {
    let (repo, handle) = initialized_watch();
    let _writer = handle.store().lock().unwrap();
    let mut watch = WatchProcess::start(repo.path(), &[]);
    let status = wait_for_watch("watch startup to fail", || watch.0.try_wait().unwrap());
    assert!(!status.success());

    let mut stdout = String::new();
    watch
        .0
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut stdout)
        .unwrap();
    assert!(stdout.is_empty(), "watch reported readiness: {stdout}");
    let mut stderr = String::new();
    watch
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(stderr.contains("already being updated"), "{stderr}");
}

#[test]
fn ready_watch_collects_an_immediate_edit_without_waiting_for_reconciliation() {
    check_watch_ready(&[]);
}

#[test]
fn quiet_watch_still_announces_readiness() {
    check_watch_ready(&["--quiet"]);
}

fn check_watch_ready(flags: &[&str]) {
    let (repo, handle) = initialized_watch();
    let current = handle.state_root().join("CURRENT");
    let first = fs::read(&current).unwrap();
    let mut watch = WatchProcess::start(repo.path(), flags);
    let mut stdout = BufReader::new(watch.0.stdout.take().unwrap());
    let (send, ready) = std::sync::mpsc::sync_channel(1);
    let reader = std::thread::spawn(move || {
        let mut line = String::new();
        let result = stdout.read_line(&mut line).map(|_| line);
        let _ = send.send(result);
    });
    let banner = ready
        .recv_timeout(WATCH_LIMIT)
        .expect("watch did not announce readiness")
        .unwrap();
    reader.join().unwrap();
    assert!(banner.starts_with("Arcana watching "), "{banner:?}");

    let mut source = fs::OpenOptions::new()
        .append(true)
        .open(repo.path().join("main.py"))
        .unwrap();
    writeln!(source, "new_value = 2").unwrap();
    drop(source);
    wait_for_watch("the edit to publish a new generation", || {
        assert!(
            watch.0.try_wait().unwrap().is_none(),
            "watch exited after readiness"
        );
        fs::read(&current)
            .ok()
            .filter(|generation| generation != &first)
    });
}

const WATCH_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);

fn initialized_watch() -> (TestDir, arcana::managed::Arcana) {
    let repo = TestDir::new("watch-readiness");
    fs::write(repo.path().join("main.py"), "value = 1\n").unwrap();
    let host = arcana::managed::AdapterHost::new(repo.path().join("adapters"));
    let (handle, _) = arcana::managed::Arcana::initialize_with_host_and_languages(
        repo.path(),
        host,
        &["python".to_owned()],
    )
    .unwrap();
    (repo, handle)
}

fn wait_for_watch<T>(expected: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + WATCH_LIMIT;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {expected}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

struct WatchProcess(std::process::Child);

impl WatchProcess {
    fn start(repo: &Path, flags: &[&str]) -> Self {
        Self(
            std::process::Command::new(env!("CARGO_BIN_EXE_arcana"))
                .args(flags)
                .args(["watch", "--repo"])
                .arg(repo)
                .args(["--debounce", "10ms", "--reconcile", "60s"])
                .env_remove("ARCANA_STATE_DIR")
                .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        )
    }
}

impl Drop for WatchProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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
fn diagnostic_flags_are_distinct_from_option_values() {
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_arcana"))
            .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
            .args(args)
            .output()
            .unwrap()
    };
    let failure = run(&["doctor", "--repo", "--json"]);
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

#[test]
fn failed_consumer_preserves_committed_identity_and_allows_targeted_retry() {
    let repo = TestDir::new("consumer-retry");
    let binary = env!("CARGO_BIN_EXE_arcana");
    let run = |args: &[&str]| {
        std::process::Command::new(binary)
            .current_dir(repo.path())
            .env_remove("ARCANA_STATE_DIR")
            .env_remove("LEXICON_ADAPTERS")
            .args(args)
            .output()
            .unwrap()
    };
    let success = |args: &[&str]| {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    fs::write(
        repo.path().join("Cargo.toml"),
        "[package]\nname='consumer_retry'\nversion='0.1.0'\n",
    )
    .unwrap();
    fs::create_dir(repo.path().join("src")).unwrap();
    let src = repo.path().join("src/lib.rs");
    fs::write(&src, "fn old_name() {}").unwrap();
    success(&["init", "--repo", ".", "--languages", "rust"]);
    success(&[
        "consumer",
        "add",
        "--name",
        "example",
        "--command",
        binary,
        "--arg",
        "bad-command",
    ]);
    fs::write(&src, "fn new_name() {}").unwrap();
    let failed = run(&["scan", "--json"]);
    assert!(!failed.status.success());
    let report: serde_json::Value = serde_json::from_slice(&failed.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&failed.stderr)));
    assert_eq!(report["outcome"], "published");
    assert!(report["delivery_error"].is_string());
    let generation = report["generation"].as_str().unwrap();
    let current: serde_json::Value =
        serde_json::from_slice(&success(&["status", "--json"])).unwrap();
    assert_eq!(current["generation"], generation);
    assert_eq!(current["snapshot_id"], report["snapshot_id"]);
    // No repeat delivery on an unchanged scan, even with the failed consumer present.
    let unchanged: serde_json::Value =
        serde_json::from_slice(&success(&["scan", "--json"])).unwrap();
    assert_eq!(unchanged["outcome"], "unchanged");
    success(&["consumer", "remove", "--name", "example"]);
    success(&[
        "consumer",
        "add",
        "--name",
        "example",
        "--command",
        binary,
        "--arg",
        "--version",
    ]);
    let retry = success(&[
        "consumer",
        "run",
        "--name",
        "example",
        "--generation",
        generation,
    ]);
    assert!(String::from_utf8_lossy(&retry).contains(generation));
    assert!(
        !run(&[
            "consumer",
            "run",
            "--name",
            "example",
            "--generation",
            "unknown"
        ])
        .status
        .success()
    );
}
