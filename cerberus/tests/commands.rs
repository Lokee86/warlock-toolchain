use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[cfg(not(target_os = "macos"))]
use cerberus::prepare;
use serde_json::{Value, json};
use tempfile::tempdir;

#[cfg(target_os = "macos")]
fn prepare(root: &Path, request: &Value) -> Result<cerberus::Prepared, cerberus::Failure> {
    cerberus::prepare_with_launcher(root, request, Path::new(env!("CARGO_BIN_EXE_cerberus")))
}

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
        "linger" => {
            // Leave a helper holding the check's output pipe after the leader exits.
            drop(
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "hold_output", "--ignored"])
                    .spawn()
                    .unwrap(),
            );
        }
        "block" => std::thread::sleep(Duration::from_secs(20)),
        _ => panic!("unknown mode"),
    }
}

fn scenario(name: &str, mode: &str) -> Value {
    json!({"path":format!("{name}/case"),"create":mode})
}

#[cfg(unix)]
#[test]
fn launcher_uses_directory_handle_and_reports_exec_failure() {
    let root = tempdir().unwrap();
    let directory = root.path().join("test");
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("case"), "red-green").unwrap();
    fs::write(root.path().join("implementation.rs"), "ok").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cerberus"))
        .arg("__cerberus_exec")
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "probe",
            "--ignored",
            "--nocapture",
            "--skip",
            LITERAL,
        ])
        .stdin(Stdio::from(fs::File::open(&directory).unwrap()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"cerberus-exec-v1\n");
    assert!(directory.join("started").exists());
    let missing = Command::new(env!("CARGO_BIN_EXE_cerberus"))
        .args(["__cerberus_exec", "cerberus-missing-test-program"])
        .stdin(Stdio::from(fs::File::open(&directory).unwrap()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(missing.stdout.starts_with(b"cerberus-exec-v1\n"));
    assert!(missing.stdout.len() > b"cerberus-exec-v1\n".len());
    let invalid = Command::new(env!("CARGO_BIN_EXE_cerberus"))
        .args(["__cerberus_exec", "cerberus-missing-test-program"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert!(!invalid.stdout.starts_with(b"cerberus-exec-v1\n"));
}

#[cfg(target_os = "macos")]
#[test]
fn invalid_launcher_handoff_is_never_a_pass() {
    let root = tempdir().unwrap();
    let request = json!({"edits":[{"path":"file","create":"x"}],
        "checks":[{"argv":["true"]}]});
    let error = cerberus::prepare_with_launcher(root.path(), &request, Path::new("/usr/bin/true"))
        .unwrap()
        .execute(|| true, || false)
        .unwrap_err();
    assert_eq!(error.code, "launch_error");
    assert_eq!(error.result["write"], "applied");
    assert_eq!(error.result["checks_run"], 0);
}

#[cfg(target_os = "macos")]
#[test]
fn replaced_launcher_is_rejected_before_writes() {
    let root = tempdir().unwrap();
    let tools = tempdir().unwrap();
    let launcher = tools.path().join("cerberus");
    fs::copy(env!("CARGO_BIN_EXE_cerberus"), &launcher).unwrap();
    let request = json!({"edits":[{"path":"file","create":"x"}],
        "checks":[{"argv":["true"]}]});
    let plan = cerberus::prepare_with_launcher(root.path(), &request, &launcher).unwrap();
    fs::rename(&launcher, tools.path().join("previous")).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_cerberus"), &launcher).unwrap();
    let error = plan.execute(|| true, || false).unwrap_err();
    assert_eq!(error.code, "stale_review");
    assert!(!root.path().join("file").exists());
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

#[cfg(target_os = "linux")]
#[test]
fn relative_script_runs_from_pinned_check_directory() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempdir().unwrap();
    let directory = root.path().join("check work");
    fs::create_dir(&directory).unwrap();
    let script = directory.join("check.sh");
    fs::write(
        &script,
        "#!/bin/sh\nread -r value < note.txt && test \"$value\" = ready\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let request = json!({
        "edits": [{"path": "check work/note.txt", "create": "ready\n"}],
        "checks": [{"argv": ["./check.sh"], "cwd": "check work"}]
    });
    let result = prepare(root.path(), &request)
        .unwrap()
        .execute(|| true, || false)
        .unwrap();
    assert_eq!(result["verification"], "passed", "{result}");
    assert_eq!(result["checks_run"], 1);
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
#[ignore = "background process for the lingering-output test"]
fn hold_output() {
    std::thread::sleep(Duration::from_secs(10));
}

#[test]
fn lingering_helper_does_not_mask_the_check_result() {
    let root = tempdir().unwrap();
    let args = json!({"edits":[scenario("one","linger")],"checks":[check("one")]});
    let result = prepare(root.path(), &args)
        .unwrap()
        .execute_with_timeout(|| true, || false, Duration::from_secs(5))
        .unwrap();
    assert_eq!(result["verification"], "passed");
    assert_eq!(result["checks_run"], 1);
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
