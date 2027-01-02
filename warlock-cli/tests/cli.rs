//! Integration coverage for the unified `warlock` front-door CLI using a
//! compiled stub helper (`warlock-test-stub`) that records forwarded
//! invocations and emits env-configured stdout/stderr/exit codes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn warlock() -> Command {
    Command::new(env!("CARGO_BIN_EXE_warlock"))
}

fn stub_source() -> &'static str {
    env!("CARGO_BIN_EXE_warlock-test-stub")
}

fn exe_name(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_owned()
    }
}

/// Copy the stub helper into `<bundle>/bin` once per requested tool.
fn make_bundle(root: &Path, tools: &[&str]) -> PathBuf {
    let bin = root.join("bin");
    fs::create_dir_all(&bin).expect("create bundle bin");
    for tool in tools {
        fs::copy(stub_source(), bin.join(exe_name(tool))).expect("copy stub tool");
    }
    root.to_path_buf()
}

fn logged(log: &Path) -> Vec<String> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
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
fn command_help_needs_no_installed_tools_or_repository_state() {
    let temp = tempfile::tempdir().unwrap();
    for name in [
        "init", "sync", "doctor", "review", "status", "find", "impact", "query", "watch", "ui",
    ] {
        let mut help = warlock();
        help.current_dir(temp.path())
            .env("WARLOCK_BUNDLE", temp.path());
        let direct = help.args([name, "--help"]).output().unwrap();
        let topic = warlock().args(["help", name]).output().unwrap();
        assert!(direct.status.success() && topic.status.success(), "{name}");
        assert_eq!(direct.stdout, topic.stdout);
        let text = String::from_utf8_lossy(&direct.stdout);
        assert!(text.contains(&format!("Usage: warlock {name} ")), "{text}");
        assert!(
            text.contains("Example:") && text.contains("--verbose") && text.contains("--quiet")
        );
        assert!(direct.stderr.is_empty());
    }
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[test]
fn sync_verbosity_preserves_json_and_quiet_preserves_failures() {
    let temp = tempfile::tempdir().unwrap();
    let bundle = make_bundle(temp.path(), &["arcana"]);
    let run = |args: &[&str]| {
        warlock()
            .env("WARLOCK_BUNDLE", &bundle)
            .args(args)
            .output()
            .unwrap()
    };
    let normal = run(&["sync", "--json"]);
    assert!(normal.status.success());
    for level in ["-v", "--verbose", "-vv", "--quiet"] {
        let output = run(&[level, "sync", "--json"]);
        assert_eq!(stdout_json(&output), stdout_json(&normal));
        let trace = stderr_text(&output);
        assert_eq!(trace.contains("running arcana scan"), level != "--quiet");
        assert_eq!(trace.contains("executable "), level == "-vv");
    }
    let quiet = run(&["sync", "--quiet"]);
    assert!(quiet.status.success() && quiet.stderr.is_empty());
    let failure = warlock()
        .args(["sync", "-q"])
        .env("WARLOCK_BUNDLE", bundle)
        .env("WARLOCK_STUB_EXIT_ARCANA", "3")
        .env("WARLOCK_STUB_STDERR_ARCANA", "no snapshot")
        .output()
        .unwrap();
    assert_eq!(failure.status.code(), Some(3));
    assert!(stderr_text(&failure).contains("no snapshot"));
}

#[test]
fn verbose_shortcut_keeps_a_failed_childs_json_diagnostic_intact() {
    let temp = tempfile::tempdir().unwrap();
    let bundle = make_bundle(temp.path(), &["arcana"]);
    let output = warlock()
        .args(["find", "name", "--json", "-vv"])
        .env("WARLOCK_BUNDLE", bundle)
        .env("WARLOCK_STUB_EXIT_ARCANA", "3")
        .env(
            "WARLOCK_STUB_STDERR_ARCANA",
            r#"{"code":"ARCANA_STATE_ERROR"}"#,
        )
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "ARCANA_STATE_ERROR");
}

#[test]
fn nested_help_and_literal_verbose_reach_the_owning_component() {
    let temp = tempfile::tempdir().unwrap();
    let bundle = make_bundle(temp.path(), &["arcana"]);
    let log = temp.path().join("args");
    for args in [
        vec!["help", "arcana", "consumer", "add"],
        vec!["-vv", "arcana", "consumer", "add", "--arg", "--verbose"],
    ] {
        let output = warlock()
            .args(args)
            .env("WARLOCK_BUNDLE", &bundle)
            .env("WARLOCK_STUB_LOG", &log)
            .output()
            .unwrap();
        assert!(output.status.success());
    }
    assert_eq!(
        logged(&log),
        [
            "arcana\thelp consumer add",
            "arcana\t-vv consumer add --arg --verbose"
        ]
    );
}

#[test]
fn version_variants_print_warlock_version() {
    let expected = format!("warlock {}", env!("CARGO_PKG_VERSION"));
    for arg in ["--version", "-V", "version"] {
        let output = warlock().arg(arg).output().expect("spawn warlock");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{arg}: {}",
            stderr_text(&output)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            expected,
            "{arg}"
        );
    }
}

#[test]
fn help_variants_print_usage() {
    for args in [vec!["--help"], vec!["-h"], vec!["help"], vec![]] {
        let output = warlock().args(&args).output().expect("spawn warlock");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr_text(&output)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("Usage:"),
            "{args:?} missing usage: {stdout}"
        );
        assert!(
            stdout.contains("doctor"),
            "{args:?} missing commands: {stdout}"
        );
    }
}

#[test]
fn unknown_command_exits_two() {
    let output = warlock().arg("bogus").output().expect("spawn warlock");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr_text(&output).contains("unknown command"),
        "stderr: {}",
        stderr_text(&output)
    );
}

#[test]
fn bundle_resolves_strictly_and_fails_cleanly() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "arcana",
            "scan",
            "--repo",
            "x",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(logged(&log), ["arcana\tscan --repo x"]);

    // A tool missing under the bundle fails cleanly even if it exists on PATH.
    let output = warlock()
        .args(["--bundle", bundle.to_str().unwrap(), "pitlord", "scan"])
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr_text(&output).contains("missing bundled `pitlord`"),
        "stderr: {}",
        stderr_text(&output)
    );

    // A completely empty bundle directory fails the same way.
    let empty = temp.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let output = warlock()
        .args(["--bundle", empty.to_str().unwrap(), "arcana", "version"])
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr_text(&output).contains("missing bundled `arcana`"));
}

#[test]
fn doctor_forwards_to_warlock_mcp() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let bundle = make_bundle(&temp.path().join("bundle"), &["warlock-mcp"]);

    let output = warlock()
        .args(["--bundle", bundle.to_str().unwrap(), "doctor", "--json"])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(
        logged(&log),
        [format!(
            "warlock-mcp\tdoctor --bundle {} --json",
            bundle.display()
        )]
    );
}

#[test]
fn init_publishes_once() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "init",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(
        logged(&log),
        [format!("arcana\tinit --repo {} --json", repo.display()),]
    );
    let payload = stdout_json(&output);
    assert_eq!(payload["schema"], "warlock.sync.v2");
    assert_eq!(payload["analysis"]["generation"], "mock-generation");
    assert_eq!(payload["ok"], true);
}

#[test]
fn init_mcp_forwards_to_warlock_mcp_init() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["warlock-mcp"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "init",
            "--mcp",
            "claude-code",
            "--repo",
            repo.to_str().unwrap(),
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let entries = logged(&log);
    assert_eq!(entries.len(), 1, "entries: {entries:?}");
    let forwarded = &entries[0];
    assert!(forwarded.starts_with("warlock-mcp\t"), "entry: {forwarded}");
    let argv = &forwarded["warlock-mcp\t".len()..];
    assert!(
        argv.starts_with("init --client claude-code"),
        "argv: {argv}"
    );
    assert!(
        argv.contains(&format!("--repo {}", repo.display())),
        "argv: {argv}"
    );
}

#[test]
fn sync_only_runs_one_scan() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "sync",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(
        logged(&log),
        [format!("arcana\tscan --repo {} --json", repo.display())]
    );
    let payload = stdout_json(&output);
    assert_eq!(payload["schema"], "warlock.sync.v2");
    assert_eq!(payload["analysis"]["generation"], "mock-generation");
    assert_eq!(payload["ok"], true);
}

#[test]
fn sync_reports_failed_step_when_scan_fails() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "sync",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .env("WARLOCK_STUB_EXIT_ARCANA", "5")
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(5));
    let payload = stdout_json(&output);
    assert_eq!(payload["schema"], "warlock.sync.v2");
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["failed_step"], "arcana scan");
    // A failed publication must not trigger another writer.
    assert_eq!(
        logged(&log),
        [format!("arcana\tscan --repo {} --json", repo.display())]
    );
}

#[test]
fn status_aggregates_components() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "status",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .env(
            "WARLOCK_STUB_STDOUT_ARCANA",
            "{\"schema\":\"arcana.status.v2\"}",
        )
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let payload = stdout_json(&output);
    assert_eq!(payload["schema"], "warlock.status.v2");
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["analysis"]["ok"], true);
    assert_eq!(payload["analysis"]["ok"], true);
    assert_eq!(payload["analysis"]["output"]["schema"], "arcana.status.v2");
    assert_eq!(payload["archivist"]["ok"], true);
    assert!(payload["pitlord_policy"].is_null());
    let entries = logged(&log);
    assert!(
        entries.iter().all(|entry| !entry.starts_with("lexicon\t")),
        "entries: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.starts_with("arcana\tstatus")),
        "entries: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.starts_with("scribe\tcheck")),
        "entries: {entries:?}"
    );
}

#[test]
fn status_exits_one_when_component_fails() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "status",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_EXIT_SCRIBE", "3")
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(1));
    let payload = stdout_json(&output);
    assert_eq!(payload["schema"], "warlock.status.v2");
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["analysis"]["ok"], true);
    assert_eq!(payload["archivist"]["ok"], false);
    assert_eq!(payload["archivist"]["exit_code"], 3);
}

#[test]
fn review_scans_without_policy_and_checks_with_policy() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["pitlord", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "review",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let payload = stdout_json(&output);
    assert_eq!(payload["schema"], "warlock.review.v2");
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["pitlord_mode"], "scan");
    assert!(
        logged(&log).iter().any(|entry| {
            entry.starts_with("pitlord\t") && entry.contains("scan") && !entry.contains("--policy")
        }),
        "entries: {:?}",
        logged(&log)
    );

    // With a policy file present, review switches to `pitlord check --policy`.
    let policy = repo.join("tools").join("pitlord").join("policy.json");
    fs::create_dir_all(policy.parent().unwrap()).unwrap();
    fs::write(&policy, b"{}\n").unwrap();
    fs::remove_file(&log).unwrap();
    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "review",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let payload = stdout_json(&output);
    assert_eq!(payload["pitlord_mode"], "check");
    let entries = logged(&log);
    assert!(
        entries.iter().any(|entry| entry
            == &format!(
                "pitlord\tcheck --repo {} --policy {} --json",
                repo.display(),
                policy.display()
            )),
        "entries: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.starts_with("scribe\tcheck"))
    );
}

#[test]
fn review_uses_explicit_policy_when_no_policy_detected() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["pitlord", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "review",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
            "--policy",
            "custom/policy.json",
            "--fail-on-warnings",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let payload = stdout_json(&output);
    assert_eq!(payload["pitlord_mode"], "check");
    let entries = logged(&log);
    assert!(
        entries.iter().any(|entry| entry
            == &format!(
                "pitlord\tcheck --repo {} --policy custom/policy.json --json --fail-on-warnings",
                repo.display()
            )),
        "entries: {entries:?}"
    );

    // Conflicting explicit policies are rejected before pitlord runs.
    fs::remove_file(&log).unwrap();
    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "review",
            "--repo",
            repo.to_str().unwrap(),
            "--policy",
            "a.json",
            "--policy=b.json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr_text(&output).contains("--policy"),
        "stderr: {}",
        stderr_text(&output)
    );
    assert!(
        !log.exists(),
        "pitlord must not run on conflicting --policy"
    );
}

#[test]
fn sync_and_status_forward_state_dir_env_overrides() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "sync",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .env("LEXICON_STATE_DIR", "lex-state")
        .env("ARCANA_STATE_DIR", "arc-state")
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(
        logged(&log),
        [format!(
            "arcana\tscan --repo {} --state arc-state --json",
            repo.display()
        ),]
    );

    fs::remove_file(&log).unwrap();
    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "status",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .env("LEXICON_STATE_DIR", "lex-state")
        .env("ARCANA_STATE_DIR", "arc-state")
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let entries = logged(&log);
    assert!(
        entries.iter().any(|entry| entry
            == &format!(
                "arcana\tstatus --repo {} --state arc-state --json",
                repo.display()
            )),
        "entries: {entries:?}"
    );
}

#[test]
fn cerberus_help_works_without_the_optional_binary() {
    let temp = tempfile::tempdir().unwrap();
    let help = warlock()
        .env("WARLOCK_BUNDLE", temp.path())
        .args(["help", "cerberus"])
        .output()
        .unwrap();
    assert!(help.status.success(), "{}", stderr_text(&help));
    assert!(String::from_utf8_lossy(&help.stdout).contains("separately built"));
}

#[test]
fn cerberus_output_flags_belong_to_the_wrapper_only_before_its_name() {
    let temp = tempfile::tempdir().unwrap();
    let bundle = make_bundle(temp.path(), &["cerberus"]);
    let log = temp.path().join("args");
    for flag in ["--quiet", "--verbose"] {
        let output = warlock()
            .args([flag, "cerberus", "apply", "--repo", "--quiet"])
            .env("WARLOCK_BUNDLE", &bundle)
            .env("WARLOCK_STUB_LOG", &log)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            stderr_text(&output).contains("starting cerberus"),
            flag == "--verbose"
        );
    }
    assert_eq!(logged(&log), ["cerberus\tapply --repo --quiet"; 2]);
}

#[test]
fn shortcuts_and_passthroughs_forward_args_and_exit_codes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(
        &temp.path().join("bundle"),
        &["arcana", "cerberus", "pitlord", "scribe", "warlock-mcp"],
    );

    let cases: [(&[&str], &str); 9] = [
        (&["watch", "--repo", "x"], "arcana\twatch --repo x"),
        (&["find", "symbol"], "arcana\tfind symbol"),
        (
            &["impact", "--name", "target"],
            "arcana\timpact --name target",
        ),
        (&["query", "--plan", "q"], "arcana\tquery --plan q"),
        (&["arcana", "scan", "--repo", "x"], "arcana\tscan --repo x"),
        (&["arcana", "status", "--json"], "arcana\tstatus --json"),
        (&["cerberus", "--help"], "cerberus\t--help"),
        (
            &["scribe", "check", "--repo", "x"],
            "scribe\tcheck --repo x",
        ),
        (&["mcp", "doctor", "--json"], "warlock-mcp\tdoctor --json"),
    ];
    for (argv, expected) in cases {
        fs::remove_file(&log).ok();
        let output = warlock()
            .args(["--bundle", bundle.to_str().unwrap()])
            .args(argv)
            .env("WARLOCK_STUB_LOG", &log)
            .output()
            .expect("spawn warlock");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{argv:?}: {}",
            stderr_text(&output)
        );
        assert_eq!(logged(&log), [expected.to_owned()], "{argv:?}");
    }

    // Exit codes pass through unchanged.
    let output = warlock()
        .args(["--bundle", bundle.to_str().unwrap(), "pitlord", "check"])
        .env("WARLOCK_STUB_EXIT_PITLORD", "7")
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(7));
}

#[test]
fn ui_reports_optional_component_and_forwards_when_present() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana"]);

    let output = warlock()
        .args(["--bundle", bundle.to_str().unwrap(), "ui"])
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr_text(&output).contains("warlock-ui"),
        "stderr: {}",
        stderr_text(&output)
    );
    assert!(
        stderr_text(&output).contains("optional"),
        "stderr: {}",
        stderr_text(&output)
    );

    let help = warlock()
        .args(["ui", "--help"])
        .output()
        .expect("spawn warlock");
    assert!(help.status.success());
    let usage = String::from_utf8_lossy(&help.stdout);
    assert!(usage.contains("native GUI") && !usage.contains("--port"));

    let bundle = make_bundle(&temp.path().join("with-ui"), &["warlock-ui"]);
    let output = warlock()
        .args(["--bundle", bundle.to_str().unwrap(), "ui", "--repo", "x"])
        .env("WARLOCK_BUNDLE", temp.path().join("unrelated"))
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let expected = format!("warlock-ui\t--repo x --bundle {}", bundle.display());
    assert_eq!(logged(&log), std::slice::from_ref(&expected));

    let output = warlock()
        .args(["ui", "--repo", "x", "--bundle", bundle.to_str().unwrap()])
        .env("WARLOCK_BUNDLE", temp.path().join("unrelated"))
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr_text(&output));
    assert_eq!(logged(&log), [expected.clone(), expected]);

    let missing = warlock().args(["ui", "--bundle"]).output().unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert!(stderr_text(&missing).contains("missing value"));
}

#[test]
fn init_runs_scribe_init_when_docs_tree_has_no_archivist_config() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "init",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    assert_eq!(
        logged(&log),
        [
            format!("arcana\tinit --repo {} --json", repo.display()),
            format!("scribe\tinit --repo {}", repo.display()),
        ]
    );
}

#[test]
fn optional_scribe_skip_keeps_init_json_parseable() {
    let temp = tempfile::tempdir().unwrap();
    let bundle = make_bundle(temp.path(), &["arcana"]);
    fs::create_dir(temp.path().join("docs")).unwrap();
    for level in ["--verbose", "--quiet"] {
        let output = warlock()
            .current_dir(temp.path())
            .env("WARLOCK_BUNDLE", &bundle)
            .args(["init", "--json", level])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr_text(&output));
        assert_eq!(stdout_json(&output)["ok"], true);
        assert_eq!(
            stderr_text(&output).contains("skipping optional scribe"),
            level == "--verbose"
        );
    }
}

#[test]
fn init_skips_scribe_init_when_archivist_config_exists_or_docs_missing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(repo.join("archivist.toml"), "docs_root = \"docs\"\n").unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "init",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    // Existing archivist.toml => scribe init is not invoked (and the bundle
    // does not even provide scribe).
    assert_eq!(
        logged(&log),
        [format!("arcana\tinit --repo {} --json", repo.display()),]
    );
}

#[test]
fn obsolete_lexicon_command_is_rejected() {
    let result = warlock().args(["lexicon", "status"]).output().unwrap();
    assert!(!result.status.success());
}

#[test]
fn initialization_returns_one_receipt_when_scribe_is_unavailable() {
    let temp = tempfile::tempdir().unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["arcana"]);
    let repo = temp.path().join("repo");
    fs::create_dir_all(repo.join("docs")).unwrap();
    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "init",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr_text(&output));
    let result = stdout_json(&output);
    assert_eq!(result["archivist"]["output"]["skipped"], true);
    assert_eq!(result["analysis"]["generation"], "mock-generation");
}

#[test]
fn review_verifies_the_implicit_pin_and_propagates_state_errors() {
    let temp = tempfile::tempdir().unwrap();
    let log = temp.path().join("invocations.log");
    let bundle = make_bundle(&temp.path().join("bundle"), &["pitlord", "scribe"]);
    let repo = temp.path().join("repo");
    let adapters = bundle.join("adapters");
    fs::create_dir(&repo).unwrap();
    fs::create_dir_all(adapters.join("python")).unwrap();
    fs::write(repo.join("base.py"), "def base(): pass\n").unwrap();
    arcana::Arcana::initialize_with_languages(&repo, &adapters, &["python".into()]).unwrap();

    let out = warlock()
        .arg("--bundle")
        .arg(bundle)
        .args(["review", "--json", "--repo"])
        .arg(repo)
        .env("WARLOCK_STUB_LOG", &log)
        .env("WARLOCK_STUB_EXIT_PITLORD", "3")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "{}", stderr_text(&out));
    assert_eq!(stdout_json(&out)["pitlord"]["exit_code"], 3);
    let calls = logged(&log);
    let pitlord = calls.iter().find(|e| e.starts_with("pitlord")).unwrap();
    assert!(pitlord.contains("--snapshot") && pitlord.contains("--verify-current"));
}

#[test]
fn review_passes_one_explicit_graph_to_both_readers() {
    let temp = tempfile::tempdir().unwrap();
    let log = temp.path().join("invocations.log");
    let bundle = make_bundle(&temp.path().join("bundle"), &["pitlord", "scribe"]);
    let graph = temp.path().join("artifact");
    fs::create_dir(&graph).unwrap();
    let review = |args: &[&str]| {
        warlock()
            .arg("--bundle")
            .arg(&bundle)
            .arg("review")
            .arg("--repo")
            .arg(temp.path())
            .args(args)
            .env("WARLOCK_STUB_LOG", &log)
            .output()
            .unwrap()
    };
    let out = review(&["--json", &format!("--snapshot={}", graph.display())]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert!(stdout_json(&out)["analysis"].is_null());
    let calls = logged(&log);
    for (tool, flag) in [("pitlord", "--snapshot"), ("scribe", "--arcana")] {
        let entry = calls.iter().find(|e| e.starts_with(tool)).unwrap();
        assert!(
            entry.contains(flag) && entry.contains(graph.to_str().unwrap()),
            "{entry}"
        );
    }
    assert!(!calls.iter().any(|a| a.contains("--verify-current")));
    let rejected = review(&["--snapshot", "one", "--snapshot=two"]);
    assert_eq!(rejected.status.code(), Some(2));
    assert_eq!(logged(&log), calls);
}

#[test]
fn review_path_prefix_preserves_flag_looking_values() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["pitlord", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "review",
            "--repo",
            repo.to_str().unwrap(),
            "--path-prefix",
            "--quiet",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let entries = logged(&log);
    assert!(
        entries.iter().any(|entry| entry
            == &format!(
                "pitlord\tscan --repo {} --json --path-prefix --quiet",
                repo.display()
            )),
        "entries: {entries:?}"
    );
}

#[test]
fn review_ratchet_names_a_file_in_scan_mode() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["pitlord", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "review",
            "--repo",
            repo.to_str().unwrap(),
            "--ratchet-seed",
            "--ratchet",
            "--quiet",
            "--analyzers",
            "architecture",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let entries = logged(&log);
    assert!(
        entries.iter().any(|entry| entry
            == &format!(
                "pitlord\tscan --repo {} --json --ratchet-seed --ratchet --quiet --analyzers architecture",
                repo.display()
            )),
        "entries: {entries:?}"
    );
}

#[test]
fn review_ratchet_is_a_switch_in_check_mode() {
    let temp = tempfile::tempdir().expect("tempdir");
    let log = temp.path().join("invocations.log");
    let repo = temp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    let bundle = make_bundle(&temp.path().join("bundle"), &["pitlord", "scribe"]);

    let output = warlock()
        .args([
            "--bundle",
            bundle.to_str().unwrap(),
            "review",
            "--repo",
            repo.to_str().unwrap(),
            "--policy",
            "custom/policy.json",
            "--ratchet",
            "--quiet",
        ])
        .env("WARLOCK_STUB_LOG", &log)
        .output()
        .expect("spawn warlock");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_text(&output));
    let entries = logged(&log);
    assert!(
        entries.iter().any(|entry| entry
            == &format!(
                "pitlord\tcheck --repo {} --policy custom/policy.json --json --ratchet",
                repo.display()
            )),
        "entries: {entries:?}"
    );
    assert!(
        entries.iter().all(|entry| !entry.contains("--quiet")),
        "--quiet must stay a global output flag in check mode: {entries:?}"
    );
}
