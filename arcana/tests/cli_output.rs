use std::process::{Command, Output};

fn arcana(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcana"))
        .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn leading_state_keeps_the_command_help_topic() {
    let expected = arcana(&["scan", "--help"]);
    assert!(expected.status.success());
    for args in [
        &["--state", "graph", "scan", "--help"][..],
        &["--state=graph", "scan", "-h"],
    ] {
        assert_eq!(arcana(args).stdout, expected.stdout);
    }
}

#[test]
fn help_describes_current_consumer_and_query_selectors() {
    let consumer = arcana(&["consumer", "run", "--help"]);
    assert!(consumer.status.success());
    let help = String::from_utf8(consumer.stdout).unwrap();
    assert!(help.contains("--generation") && !help.contains("--snapshot"));
    let query = arcana(&["help", "query"]);
    assert!(query.status.success());
    let help = String::from_utf8(query.stdout).unwrap();
    for flag in [
        "--repo",
        "--generation",
        "--snapshot",
        "--graph",
        "--catalogue",
    ] {
        assert!(help.contains(flag), "{flag}");
    }
}

#[test]
fn scan_help_precedes_state_creation_and_option_validation() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("graph");
    let result = arcana(&[
        "scan",
        "--state",
        state.to_str().unwrap(),
        "--repo",
        scratch.path().to_str().unwrap(),
        "--help",
    ]);
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert!(!state.exists());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("Usage: arcana scan"));
    assert!(text.contains("--repo"));
    assert_eq!(text.as_bytes(), arcana(&["help", "scan"]).stdout);
}

#[test]
fn output_controls_leave_status_json_intact() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().to_str().unwrap();
    let plain = arcana(&["status", "--state", state, "--json"]);
    assert!(plain.status.success());
    assert!(plain.stderr.is_empty());
    serde_json::from_slice::<serde_json::Value>(&plain.stdout).unwrap();

    let verbose = arcana(&["status", "--verbose", "--state", state, "--json"]);
    let detailed = arcana(&["-vv", "status", "--state", state, "--json"]);
    let quiet = arcana(&["status", "--quiet", "--state", state, "--json"]);
    for result in [&verbose, &detailed, &quiet] {
        assert!(result.status.success());
        assert_eq!(result.stdout, plain.stdout);
    }
    assert!(quiet.stderr.is_empty());
    let log = String::from_utf8(verbose.stderr).unwrap();
    assert!(log.contains("Reading Arcana state"));
    assert!(!log.contains("CURRENT"));
    assert!(
        String::from_utf8(detailed.stderr)
            .unwrap()
            .contains("CURRENT")
    );
}

#[test]
fn json_errors_keep_stderr_machine_readable_with_verbose_flags() {
    for level in ["-v", "-vv", "--quiet"] {
        let result = arcana(&["impact", "--json", level]);
        assert_eq!(result.status.code(), Some(2));
        let error: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
        assert_eq!(error["schema"], "warlock.diagnostic.v1");
    }
}

#[test]
fn verbose_lookup_errors_with_inline_json_are_one_diagnostic() {
    let scratch = tempfile::tempdir().unwrap();
    let result = arcana(&[
        "find",
        "missing",
        "--repo",
        scratch.path().to_str().unwrap(),
        "--json=true",
        "-v",
    ]);
    assert!(!result.status.success());
    let error: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(error["schema"], "warlock.diagnostic.v1");
}

#[test]
fn detailed_errors_do_not_disclose_query_or_credentials() {
    let result = arcana(&[
        "semantic-query",
        "--query",
        "private-query",
        "--endpoint",
        "http://localhost:12345/secret-endpoint",
        "-vv",
        "--unexpected",
    ]);
    assert_eq!(result.status.code(), Some(2));
    let log = String::from_utf8(result.stderr).unwrap();
    assert!(log.contains("--unexpected"));
    assert!(!log.contains("private-query"));
    assert!(!log.contains("secret-endpoint"));
}

fn fixture(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let scratch = tempfile::tempdir().unwrap();
    let repository = scratch.path().join(name);
    let adapters = scratch.path().join("adapters");
    std::fs::create_dir_all(&repository).unwrap();
    std::fs::create_dir_all(&adapters).unwrap();
    arcana::managed::save_config(&repository, &adapters).unwrap();
    (scratch, repository)
}

#[test]
fn nested_help_does_not_register_a_consumer() {
    let (_scratch, repository) = fixture("cli-help");
    let result = Command::new(env!("CARGO_BIN_EXE_arcana"))
        .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
        .current_dir(&repository)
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
    assert!(usage.contains("Usage: arcana consumer add"));
    assert!(usage.contains("--timeout"));
    assert!(
        !arcana::managed::state_root(&repository)
            .join("consumers/beta.json")
            .exists()
    );
}

#[test]
fn global_flags_preserve_literal_consumer_arguments() {
    let (_scratch, repository) = fixture("cli-verbosity");
    let result = Command::new(env!("CARGO_BIN_EXE_arcana"))
        .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
        .current_dir(&repository)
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
    let definition = arcana::managed::load_consumer_definition(
        &arcana::managed::state_root(&repository).join("consumers/beta.json"),
    )
    .unwrap();
    assert_eq!(definition.args, ["--help", "-v", "sensitive-argument"]);
    let log = String::from_utf8(result.stderr).unwrap();
    assert!(log.contains("argument count=3"));
    assert!(!log.contains("sensitive-argument"));
}

#[test]
fn unknown_help_topic_reports_json_diagnostic() {
    let result = arcana(&["missing", "--help", "--json"]);
    assert_eq!(result.status.code(), Some(2));
    let error: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(error["schema"], "warlock.diagnostic.v1");
    assert_eq!(error["code"], "ARCANA_USAGE_ERROR");

    let result = Command::new(env!("CARGO_BIN_EXE_arcana"))
        .env("WARLOCK_DIAGNOSTIC_FORMAT", "json")
        .args(["missing", "--help"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let error: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(error["schema"], "warlock.diagnostic.v1");
}

#[test]
fn value_flag_values_do_not_swallow_help_flags() {
    let scratch = tempfile::tempdir().unwrap();
    let result = arcana(&[
        "scan",
        "--repo",
        scratch.path().to_str().unwrap(),
        "--state",
        "--help",
    ]);
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("Usage: arcana scan"));
}
