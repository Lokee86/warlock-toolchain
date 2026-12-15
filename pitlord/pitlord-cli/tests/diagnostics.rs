use std::process::Command;

#[test]
fn missing_command_in_json_mode_only_writes_the_diagnostic() {
    let output = Command::new(env!("CARGO_BIN_EXE_pitlord"))
        .env("WARLOCK_DIAGNOSTIC_FORMAT", "json")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let diagnostic: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(diagnostic["code"], "PITLORD_USAGE_ERROR");
    assert_eq!(diagnostic["exit_code"], 2);
    assert!(diagnostic.get("command").is_none());
}

#[test]
fn a_policy_filename_is_not_a_format_request() {
    let output = Command::new(env!("CARGO_BIN_EXE_pitlord"))
        .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
        .args(["validate", "--policy", "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("pitlord:"));
}

#[test]
fn boolean_flags_are_command_specific() {
    for (command, option) in [
        ("diff", "--full"),
        ("calibrate", "--fail-on-mismatch"),
        ("calibrate", "--skip-revision-check"),
    ] {
        for cmd in ["validate", command] {
            let output = Command::new(env!("CARGO_BIN_EXE_pitlord"))
                .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
                .args([cmd, option, "--json"])
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&output.stderr).is_ok(),
                cmd == command
            );
        }
    }
}

#[test]
fn last_pitlord_format_selects_diagnostics() {
    for (first, last, json) in [
        ("--format=json", "text", false),
        ("--format=text", "json", true),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_pitlord"))
            .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
            .args(["check", first, "--format", last, "--policy"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output.stderr).is_ok(),
            json
        );
    }
}
