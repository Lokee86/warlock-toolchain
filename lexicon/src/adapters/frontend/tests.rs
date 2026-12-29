#[cfg(windows)]
use std::ffi::OsString;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Deserialize, Serialize};

use super::{FrontendRunner, ProtocolResponse};

#[derive(Serialize)]
struct TestRequest {
    protocol_version: u32,
}

#[derive(Debug, Deserialize)]
struct TestResponse {
    protocol_version: u32,
}

impl ProtocolResponse for TestResponse {
    fn protocol_version(&self) -> u32 {
        self.protocol_version
    }
}

#[test]
fn malformed_frontend_response_is_rejected() {
    let root = TempDirectory::new("malformed");
    let runner = scripted_frontend(&root.path, "not-json", "", 0);
    let error = run(&runner, 1).unwrap_err().to_string();
    assert!(
        error.contains("decode semantic frontend response"),
        "{error}"
    );
}

#[test]
fn empty_frontend_response_preserves_diagnostic_without_reporting_a_size_error() {
    let root = TempDirectory::new("empty");
    let runner = scripted_frontend(&root.path, "", "parse bad.go: expected package", 1);
    let error = run(&runner, 1).unwrap_err().to_string();
    assert!(error.contains("parse bad.go: expected package"), "{error}");
    assert!(!error.contains("too large"), "{error}");
}

#[test]
fn frontend_protocol_mismatch_is_rejected() {
    let root = TempDirectory::new("protocol");
    let runner = scripted_frontend(&root.path, r#"{"protocol_version":2}"#, "", 0);
    let error = run(&runner, 1).unwrap_err().to_string();
    assert!(error.contains("protocol mismatch"), "{error}");
}

#[test]
fn frontend_failure_preserves_stderr() {
    let root = TempDirectory::new("failure");
    let runner = scripted_frontend(
        &root.path,
        r#"{"protocol_version":1}"#,
        "frontend exploded",
        7,
    );
    let error = run(&runner, 1).unwrap_err().to_string();
    assert!(error.contains("frontend exploded"), "{error}");
    assert!(error.contains("semantic frontend exited"), "{error}");
}

#[test]
fn missing_frontend_reports_checked_path() {
    let missing =
        std::env::temp_dir().join(format!("lexicon-missing-frontend-{}", std::process::id()));
    let runner = FrontendRunner::explicit(missing.clone(), Vec::new());
    let error = runner.resolve().unwrap_err().to_string();
    assert!(
        error.contains("semantic frontend executable not found"),
        "{error}"
    );
    assert!(error.contains(&missing.display().to_string()), "{error}");
}

fn run(
    runner: &FrontendRunner,
    expected_protocol: u32,
) -> Result<TestResponse, crate::AdapterError> {
    runner.run_json(
        Path::new("."),
        &[],
        &Default::default(),
        expected_protocol,
        &TestRequest {
            protocol_version: expected_protocol,
        },
        &|| false,
    )
}

fn scripted_frontend(root: &Path, stdout: &str, stderr: &str, exit_code: i32) -> FrontendRunner {
    #[cfg(windows)]
    {
        let script = root.join("frontend.ps1");
        fs::write(
            &script,
            format!(
                "$null = [Console]::In.ReadLine()\n[Console]::Error.WriteLine('{}')\n[Console]::Out.WriteLine('{}')\nexit {}\n",
                stderr.replace("'", "''"),
                stdout.replace("'", "''"),
                exit_code
            ),
        )
        .unwrap();
        let system_root = std::env::var_os("SystemRoot").unwrap();
        let program = PathBuf::from(system_root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        FrontendRunner::explicit(
            program,
            vec![
                OsString::from("-NoProfile"),
                OsString::from("-ExecutionPolicy"),
                OsString::from("Bypass"),
                OsString::from("-File"),
                script.into_os_string(),
            ],
        )
    }
    #[cfg(not(windows))]
    {
        let script = root.join("frontend.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nIFS= read -r request\nprintf '%s\\n' '{}' >&2\nprintf '%s\\n' '{}'\nexit {}\n",
                stderr.replace("'", "'\\''"),
                stdout.replace("'", "'\\''"),
                exit_code
            ),
        )
        .unwrap();
        FrontendRunner::explicit(PathBuf::from("/bin/sh"), vec![script.into_os_string()])
    }
}

struct TempDirectory {
    path: PathBuf,
}

impl TempDirectory {
    fn new(label: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "lexicon-frontend-{label}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
