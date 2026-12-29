//! Integration coverage for `warlock-mcp doctor` and `warlock-mcp init`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn warlock_mcp() -> Command {
    Command::new(env!("CARGO_BIN_EXE_warlock-mcp"))
}

fn run(args: &[&str]) -> Output {
    warlock_mcp()
        .args(args)
        .output()
        .expect("spawn warlock-mcp")
}

fn run_with_path(exe: &Path, args: &[&str], path: &Path) -> Output {
    Command::new(exe)
        .args(args)
        .env("PATH", path)
        .output()
        .expect("spawn warlock-mcp")
}

/// Stage a bundle bin/ where each named tool is a copy of the warlock-mcp
/// binary, so every tool reports the expected version. Returns the staged
/// warlock-mcp executable; running it keeps sibling resolution inside the
/// staged bin directory.
fn stage_bundle(root: &Path, tools: &[&str]) -> PathBuf {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe_suffix = if cfg!(windows) { ".exe" } else { "" };
    for tool in tools {
        std::fs::copy(
            env!("CARGO_BIN_EXE_warlock-mcp"),
            bin.join(format!("{tool}{exe_suffix}")),
        )
        .unwrap();
    }
    bin.join(format!("warlock-mcp{exe_suffix}"))
}

fn stdout_json(output: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("invalid JSON stdout ({error}): {stdout}"))
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn help_lists_subcommands() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("doctor"), "usage missing doctor: {stdout}");
    assert!(stdout.contains("init"), "usage missing init: {stdout}");
}

#[test]
fn init_help_explains_writes_and_never_creates_the_target() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config.toml");
    let output = run(&["init", "--write", path.to_str().unwrap(), "--help"]);
    assert!(output.status.success());
    assert!(!path.exists());
    assert_eq!(output.stdout, run(&["help", "init"]).stdout);
    let text = String::from_utf8(output.stdout).unwrap();
    for piece in [
        "--force",
        "--verbose",
        "--quiet",
        "warlock-mcp init --repo . --client codex",
    ] {
        assert!(text.contains(piece), "{text}");
    }
}

#[test]
fn verbosity_preserves_rendered_config_and_keeps_values_off_stderr() {
    let invoke = |level: &str| {
        run(&[
            level,
            "init",
            "--repo",
            ".",
            "--json",
            "--server-name",
            "private-entry",
        ])
    };
    let verbose = invoke("-v");
    let detailed = invoke("-vv");
    let quiet = invoke("--quiet");
    assert!(quiet.status.success());
    assert_eq!(stdout_json(&verbose), stdout_json(&quiet));
    assert_eq!(stdout_json(&detailed), stdout_json(&quiet));
    assert!(quiet.stderr.is_empty());
    assert!(stderr_text(&verbose).contains("Rendering configuration"));
    assert!(!stderr_text(&verbose).contains("bundle included"));
    assert!(stderr_text(&detailed).contains("bundle included"));
    assert!(!stderr_text(&detailed).contains("private-entry"));
}

#[test]
fn quiet_init_keeps_config_and_errors_but_skips_the_target_hint() {
    let output = run(&["init", "--repo", ".", "--quiet"]);
    assert!(output.status.success());
    assert!(stdout_json(&output)["mcpServers"].is_object());
    assert!(output.stderr.is_empty());
    let invalid = run(&["init", "--quiet"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(stderr_text(&invalid).contains("--repo"));
}

#[test]
fn doctor_json_reports_six_binaries() {
    let output = run(&["doctor", "--json"]);
    // Other toolchain binaries are typically absent next to the test binary.
    assert!(matches!(output.status.code(), Some(0) | Some(1)));
    let report = stdout_json(&output);
    assert_eq!(report["schema"], "warlock.doctor.v1");
    assert!(report["expected_version"].is_string());
    let binaries = report["binaries"].as_array().expect("binaries array");
    assert_eq!(binaries.len(), 6);
    let names: Vec<&str> = binaries
        .iter()
        .map(|entry| entry["name"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        names,
        [
            "lexicon",
            "arcana",
            "pitlord",
            "scribe",
            "warlock-mcp",
            "warlock"
        ]
    );
    let self_entry = &binaries[4];
    assert_eq!(self_entry["found"], true);
    assert_eq!(self_entry["matches_expected"], true);
    for entry in &binaries[..5] {
        assert_eq!(
            entry["required"], true,
            "{} must be required",
            entry["name"]
        );
    }
    assert_eq!(binaries[5]["required"], false);
    assert!(report["repo"].is_null(), "repo must be null without --repo");
}

#[test]
fn doctor_json_reports_repo_health() {
    let temp = tempfile::tempdir().expect("tempdir");
    let output = run(&["doctor", "--json", "--repo", temp.path().to_str().unwrap()]);
    let report = stdout_json(&output);
    let repo = &report["repo"];
    assert_eq!(repo["exists"], true);
    assert_eq!(repo["lexicon_initialized"], false);
    assert_eq!(repo["arcana_initialized"], false);
    assert_eq!(repo["pitlord_policy_present"], false);
    assert!(
        repo["next_steps"]
            .as_array()
            .is_some_and(|steps| !steps.is_empty())
    );
    assert_eq!(
        report["ok"],
        report["binaries"]
            .as_array()
            .expect("binaries")
            .iter()
            .all(|binary| {
                (binary["found"] == true && binary["matches_expected"] == true)
                    || (binary["found"] == false && binary["required"] == false)
            })
    );
}

#[test]
fn doctor_initialized_repo_marks_components() {
    let temp = tempfile::tempdir().expect("tempdir");
    let warlock = temp.path().join(".warlock");
    std::fs::create_dir_all(warlock.join("lexicon").join("snapshots")).unwrap();
    std::fs::create_dir_all(warlock.join("arcana")).unwrap();
    std::fs::write(warlock.join("arcana").join("graph.db"), b"").unwrap();
    std::fs::write(temp.path().join(".pitlord.toml"), b"").unwrap();
    let output = run(&["doctor", "--json", "--repo", temp.path().to_str().unwrap()]);
    let repo = stdout_json(&output);
    let repo = &repo["repo"];
    assert_eq!(repo["lexicon_initialized"], true);
    assert_eq!(repo["arcana_initialized"], true);
    assert_eq!(repo["pitlord_policy_present"], true);
    assert_eq!(repo["next_steps"], Value::Array(Vec::new()));
}

#[test]
fn doctor_missing_repo_exits_one() {
    let temp = tempfile::tempdir().expect("tempdir");
    let missing = temp.path().join("missing");
    let output = run(&["doctor", "--json", "--repo", missing.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let report = stdout_json(&output);
    assert_eq!(report["ok"], false);
    assert_eq!(report["repo"]["exists"], false);
}

#[test]
fn subcommand_help_exits_zero() {
    for subcommand in ["doctor", "init"] {
        for flag in ["--help", "-h"] {
            let output = run(&[subcommand, flag]);
            assert_eq!(
                output.status.code(),
                Some(0),
                "{subcommand} {flag}: {}",
                stderr_text(&output)
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                stdout.contains(subcommand),
                "{subcommand} {flag} usage missing: {stdout}"
            );
        }
    }
}

#[test]
fn doctor_unknown_flag_exits_two() {
    let output = run(&["doctor", "--bogus"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn doctor_bundle_missing_warlock_mcp_exits_one() {
    let temp = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(temp.path().join("bin")).unwrap();
    let output = run(&[
        "doctor",
        "--json",
        "--bundle",
        temp.path().to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let report = stdout_json(&output);
    let self_entry = report["binaries"]
        .as_array()
        .expect("binaries")
        .iter()
        .find(|binary| binary["name"] == "warlock-mcp")
        .expect("warlock-mcp entry");
    assert_eq!(self_entry["found"], false);
    assert_eq!(self_entry["matches_expected"], false);
}

#[test]
fn doctor_bundle_probes_bundled_warlock_mcp() {
    let temp = tempfile::tempdir().expect("tempdir");
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = if cfg!(windows) {
        "warlock-mcp.exe"
    } else {
        "warlock-mcp"
    };
    std::fs::copy(env!("CARGO_BIN_EXE_warlock-mcp"), bin.join(exe)).unwrap();
    let output = run(&[
        "doctor",
        "--json",
        "--bundle",
        temp.path().to_str().unwrap(),
    ]);
    let report = stdout_json(&output);
    let self_entry = report["binaries"]
        .as_array()
        .expect("binaries")
        .iter()
        .find(|binary| binary["name"] == "warlock-mcp")
        .expect("warlock-mcp entry");
    assert_eq!(self_entry["found"], true);
    assert_eq!(self_entry["matches_expected"], true);
    assert!(
        self_entry["path"]
            .as_str()
            .is_some_and(|path| Path::new(path).starts_with(temp.path()))
    );
}

#[test]
fn doctor_five_program_bundle_exits_zero() {
    let bundle = tempfile::tempdir().expect("bundle");
    let empty_path = tempfile::tempdir().expect("empty path");
    let staged = stage_bundle(
        bundle.path(),
        &["lexicon", "arcana", "pitlord", "scribe", "warlock-mcp"],
    );
    let output = run_with_path(
        &staged,
        &[
            "doctor",
            "--json",
            "--bundle",
            bundle.path().to_str().unwrap(),
        ],
        empty_path.path(),
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let report = stdout_json(&output);
    assert_eq!(report["ok"], true);
    let binaries = report["binaries"].as_array().expect("binaries");
    let warlock = binaries
        .iter()
        .find(|binary| binary["name"] == "warlock")
        .expect("warlock entry");
    assert_eq!(warlock["required"], false);
    assert_eq!(warlock["found"], false);
}

#[test]
fn doctor_missing_required_binary_exits_one() {
    let bundle = tempfile::tempdir().expect("bundle");
    let empty_path = tempfile::tempdir().expect("empty path");
    let staged = stage_bundle(
        bundle.path(),
        &["lexicon", "pitlord", "scribe", "warlock-mcp"],
    );
    let output = run_with_path(
        &staged,
        &[
            "doctor",
            "--json",
            "--bundle",
            bundle.path().to_str().unwrap(),
        ],
        empty_path.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let report = stdout_json(&output);
    assert_eq!(report["ok"], false);
    let arcana = report["binaries"]
        .as_array()
        .expect("binaries")
        .iter()
        .find(|binary| binary["name"] == "arcana")
        .expect("arcana entry");
    assert_eq!(arcana["found"], false);
    assert_eq!(arcana["required"], true);
}

#[test]
fn doctor_mismatched_optional_warlock_exits_one() {
    let bundle = tempfile::tempdir().expect("bundle");
    let empty_path = tempfile::tempdir().expect("empty path");
    let staged = stage_bundle(
        bundle.path(),
        &["lexicon", "arcana", "pitlord", "scribe", "warlock-mcp"],
    );
    // A present but non-runnable optional binary reports a version mismatch.
    let warlock_exe = if cfg!(windows) {
        "warlock.exe"
    } else {
        "warlock"
    };
    std::fs::write(bundle.path().join("bin").join(warlock_exe), b"stub").unwrap();
    let output = run_with_path(
        &staged,
        &[
            "doctor",
            "--json",
            "--bundle",
            bundle.path().to_str().unwrap(),
        ],
        empty_path.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let report = stdout_json(&output);
    let warlock = report["binaries"]
        .as_array()
        .expect("binaries")
        .iter()
        .find(|binary| binary["name"] == "warlock")
        .expect("warlock entry");
    assert_eq!(warlock["found"], true);
    assert_eq!(warlock["matches_expected"], false);
}

#[test]
fn doctor_empty_bundle_never_resolves_from_it() {
    let temp = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(temp.path().join("bin")).unwrap();
    let output = run(&[
        "doctor",
        "--json",
        "--bundle",
        temp.path().to_str().unwrap(),
    ]);
    // Exit depends on whether the other binaries resolve via sibling/PATH.
    assert!(matches!(output.status.code(), Some(0) | Some(1)));
    let report = stdout_json(&output);
    for binary in report["binaries"].as_array().expect("binaries") {
        if let Some(path) = binary["path"].as_str() {
            assert!(
                !Path::new(path).starts_with(temp.path()),
                "{} resolved from empty bundle",
                binary["name"]
            );
        }
    }
}

fn init_args(temp: &Path, extra: &[&str]) -> Vec<String> {
    let repo = temp.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let mut args = vec!["init".to_owned(), "--repo".to_owned()];
    args.push(repo.to_string_lossy().into_owned());
    args.extend(extra.iter().map(|arg| (*arg).to_owned()));
    args
}

fn init_config(client: &str) -> Value {
    let temp = tempfile::tempdir().expect("tempdir");
    let args = init_args(temp.path(), &["--json", "--client", client]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(
        output.status.code(),
        Some(0),
        "init {client} failed: {}",
        stderr_text(&output)
    );
    let report = stdout_json(&output);
    assert_eq!(report["schema"], "warlock.mcp-init.v1");
    assert_eq!(report["client"], client);
    assert!(report["written_to"].is_null());
    report["config"].clone()
}

#[test]
fn init_json_clients_render_expected_keys() {
    for (client, key) in [
        ("claude-code", "mcpServers"),
        ("cursor", "mcpServers"),
        ("devin", "mcpServers"),
        ("generic", "mcpServers"),
        ("hermes", "mcp_servers"),
    ] {
        let config = init_config(client);
        let entry = &config[key]["warlock"];
        assert!(entry["command"].is_string(), "{client} missing command");
        let args = entry["args"].as_array().expect("args array");
        assert_eq!(args[0], "--repo");
        assert_eq!(args[2], "--data-dir");
        assert_eq!(args.len(), 4);
        assert_eq!(
            entry.get("type").and_then(Value::as_str) == Some("stdio"),
            client == "claude-code",
            "{client} stdio type mismatch"
        );
    }
}

#[test]
fn init_codex_renders_toml() {
    let temp = tempfile::tempdir().expect("tempdir");
    let args = init_args(temp.path(), &["--json", "--client", "codex"]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(0));
    let report = stdout_json(&output);
    assert_eq!(report["format"], "toml");
    let rendered = report["rendered"].as_str().expect("rendered string");
    let lines: Vec<&str> = rendered.lines().collect();
    assert_eq!(lines[0], "[mcp_servers.warlock]");
    assert!(lines[1].starts_with("command = \""));
    assert!(lines[2].starts_with("args = [\"--repo\""));
    if cfg!(windows) {
        assert!(rendered.contains("\\\\"), "windows paths must be escaped");
    }
    // TOML section must round-trip through a strict parser structure: the
    // config mirror carries identical data in structured form.
    assert!(report["config"]["mcp_servers"]["warlock"]["command"].is_string());
}

#[test]
fn init_default_data_dir_is_outside_repo() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo = temp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let args = init_args(temp.path(), &["--json"]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(0));
    let config = stdout_json(&output);
    let entry = &config["config"]["mcpServers"]["warlock"];
    let args = entry["args"].as_array().expect("args");
    let data_dir = PathBuf::from(args[3].as_str().expect("data dir"));
    assert!(data_dir.is_absolute(), "data dir must be absolute");
    let canonical_repo = std::fs::canonicalize(&repo).expect("canonical repo");
    assert!(
        !data_dir.starts_with(&canonical_repo) && !data_dir.starts_with(&repo),
        "data dir {data_dir:?} must be outside {repo:?}"
    );
}

#[test]
fn init_explicit_bundle_and_command_append_args() {
    let temp = tempfile::tempdir().expect("tempdir");
    let bundle = temp.path().join("bundle");
    let args = init_args(
        temp.path(),
        &[
            "--json",
            "--bundle",
            bundle.to_str().unwrap(),
            "--command",
            "warlock-mcp",
        ],
    );
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(0));
    let config = stdout_json(&output);
    let args = config["config"]["mcpServers"]["warlock"]["args"]
        .as_array()
        .expect("args")
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()
        .expect("string args");
    assert_eq!(args.len(), 6);
    assert_eq!(args[4], "--bundle");
    assert!(args[5].contains("bundle"));
}

#[test]
fn init_write_create_refuse_and_force() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("nested").join("mcp.json");
    let target_str = target.to_str().unwrap().to_owned();

    let args = init_args(temp.path(), &["--write", &target_str]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert!(target.is_file());
    assert!(stderr_text(&output).contains("# Wrote "));

    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr_text(&output).contains("--force"));

    let args = init_args(temp.path(), &["--write", &target_str, "--force"]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
}

#[test]
fn init_write_json_reports_written_to() {
    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("mcp.json");
    let target_str = target.to_str().unwrap().to_owned();
    let args = init_args(temp.path(), &["--json", "--write", &target_str]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(0));
    let report = stdout_json(&output);
    assert_eq!(report["written_to"], Value::String(target_str));
}

#[test]
fn init_requires_repo() {
    let output = run(&["init"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr_text(&output).contains("--repo"));
}

#[test]
fn init_rejects_unknown_client_and_empty_name() {
    let temp = tempfile::tempdir().expect("tempdir");
    let args = init_args(temp.path(), &["--client", "bogus"]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(2));

    let args = init_args(temp.path(), &["--server-name", " "]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn init_custom_server_name() {
    let temp = tempfile::tempdir().expect("tempdir");
    let args = init_args(temp.path(), &["--json", "--server-name", "my-server"]);
    let output = run(&args.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(output.status.code(), Some(0));
    let config = stdout_json(&output);
    assert!(config["config"]["mcpServers"]["my-server"].is_object());
}
