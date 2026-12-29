use std::process::{Command, Output};

fn arcana(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcana"))
        .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn sync_help_precedes_state_creation_and_option_validation() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("graph");
    let result = arcana(&[
        "sync",
        "--state",
        state.to_str().unwrap(),
        "--register",
        "--help",
    ]);
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert!(!state.exists());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("Usage: arcana sync"));
    assert!(text.contains("--fail-on-warnings"));
    assert_eq!(text.as_bytes(), arcana(&["help", "sync"]).stdout);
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
