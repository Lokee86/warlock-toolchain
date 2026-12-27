use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use cerberus::prepare;
use serde_json::{Value, json};
use tempfile::tempdir;

const LITERAL: &str = "space ' ; & $HOME | & echo injected > hijacked";

fn check(dirname: &str) -> Value {
    json!({"cwd":dirname, "argv":[std::env::current_exe().unwrap(), "--exact", "probe", "--ignored", "--nocapture","--skip", LITERAL]})
}

// The same executable doubles as a portable test runner. No installed test tools
// or shell conventions are prerequisites for these checks.
#[test]
#[ignore = "invoked by integration tests in a temporary checkout"]
fn probe() {
    assert_eq!(std::env::args().next_back().as_deref(), Some(LITERAL));
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).unwrap();
    assert!(bytes.is_empty());
    let mode = fs::read_to_string("case").unwrap();
    fs::write("started", "yes").unwrap();
    match mode.as_str() {
        "sees-all" => {
            assert_eq!(fs::read_to_string("../project").unwrap(), "ready");
            assert_eq!(fs::read_to_string("../next/case").unwrap(), "ordered");
        }
        "ordered" => assert!(Path::new("../first check/started").exists()),
        "fail" => {
            eprintln!("src/lib.rs:46: expected 42");
            print!("{}", "a".repeat(256 * 1024));
            std::io::stdout().flush().unwrap();
            eprintln!("one failing test");
            std::process::exit(9);
        }
        "red-green" => assert!(Path::new("../implementation.rs").exists()),
        "block" => std::thread::sleep(Duration::from_secs(20)),
        _ => panic!("unknown mode"),
    }
}

fn scenario(name: &str, mode: &str) -> Value {
    json!({"path":format!("{name}/case"),"create":mode})
}

#[test]
fn ordered_commands_receive_literal_args_closed_stdin_and_see_all_changes() {
    let root = tempdir().unwrap();
    let args = json!({
        "edits":[scenario("first check","sees-all"), scenario("next","ordered"),
            {"path":"project","create":"ready"}],
        "checks":[check("first check"),check("next")]
    });
    let plan = prepare(root.path(), &args).unwrap();
    assert!(plan.runs_commands());
    assert_eq!(plan.review()["checks"], args["checks"]);
    let result = plan.execute(|| true, || false).unwrap();
    assert_eq!(
        result,
        json!({"write":"applied","files":3,"verification":"passed","checks_run":2,"checks_total":2})
    );
    assert!(!root.path().join("first check/hijacked").exists());
    assert!(root.path().join("next/started").exists());
}

#[test]
fn failed_check_bounds_logs_skips_other_checks_and_returns_normal_cli_failure() {
    let root = tempdir().unwrap();
    let request = json!({"edits":[scenario("one","fail"),scenario("next","fail")],
        "checks":[check("one"),check("next")]});
    let mut child = Command::new(env!("CARGO_BIN_EXE_cerberus"))
        .args(["apply", "--repo"])
        .arg(root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.len() < 5000);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["verification"], "failed");
    assert_eq!(result["check"], 1);
    assert_eq!(result["checks_run"], 1);
    assert_eq!(result["checks_total"], 2);
    assert_eq!(result["exit_code"], 9);
    assert_eq!(result["truncated"], true);
    let text = result["diagnostic"].as_str().unwrap();
    assert!(text.contains("src/lib.rs:46: expected 42") && text.contains("one failing test"));
    assert!(!root.path().join("next/started").exists());
}

#[test]
fn test_first_then_implementation_keeps_initial_edits() {
    let root = tempdir().unwrap();
    let apply = |edit: Value| {
        let request = json!({"edits":[edit],"checks":[check("test")]});
        prepare(root.path(), &request)
            .unwrap()
            .execute(|| true, || false)
            .unwrap()
    };
    let red = apply(scenario("test", "red-green"));
    assert_eq!(red["verification"], "failed");
    assert_eq!(
        fs::read_to_string(root.path().join("test/case")).unwrap(),
        "red-green"
    );
    let green = apply(json!({"path":"implementation.rs","create":"// first implementation"}));
    assert_eq!(green["verification"], "passed");
}

#[test]
fn revoked_or_cancelled_check_is_stopped_and_reports_saved_files() {
    for revoke in [true, false] {
        let root = tempdir().unwrap();
        let args = json!({"edits":[scenario("one","block")],"checks":[check("one")]});
        let plan = prepare(root.path(), &args).unwrap();
        let started = || root.path().join("one/started").exists();
        let failed = plan
            .execute_with_timeout(
                || !revoke || !started(),
                || !revoke && started(),
                Duration::from_secs(6),
            )
            .unwrap_err();
        assert_eq!(
            failed.code,
            if revoke { "access_denied" } else { "cancelled" }
        );
        assert_eq!(failed.result["write"], "applied");
        assert_eq!(failed.result["verification"], "error");
        assert_eq!(failed.result["checks_run"], 1);
        assert!(
            failed.result.get("cleanup_uncertain").is_none(),
            "{failed:?}"
        );
        assert!(root.path().join("one/case").exists());
    }
}

#[test]
fn timeout_and_lost_authority_before_launch_never_pass() {
    for missing_grant in [true, false] {
        let root = tempdir().unwrap();
        let args = json!({"edits":[scenario("one","block")],"checks":[check("one")]});
        let plan = prepare(root.path(), &args).unwrap();
        let approved = || !missing_grant || !root.path().join("one/case").exists();
        let failed = plan
            .execute_with_timeout(approved, || false, Duration::from_millis(400))
            .unwrap_err();
        assert_eq!(
            failed.code,
            if missing_grant {
                "access_denied"
            } else {
                "timeout"
            }
        );
        assert_eq!(failed.result["checks_run"], usize::from(!missing_grant));
        assert_eq!(failed.result["verification"], "error");
        assert_eq!(failed.result["write"], "applied");
        if missing_grant {
            assert!(!root.path().join("one/started").exists());
        }
    }
}
