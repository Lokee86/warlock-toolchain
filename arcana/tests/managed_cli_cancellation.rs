#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

struct Fixture {
    _temp: tempfile::TempDir,
    repository: PathBuf,
    helper: PathBuf,
    helper_pid: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let repository = temp.path().join("repo");
        let helper = temp.path().join("blocking-helper");
        let helper_pid = temp.path().join("helper.pid");
        fs::create_dir(&repository).unwrap();
        fs::write(repository.join("first.py"), "value = 1\n").unwrap();
        fs::write(
            &helper,
            "#!/bin/sh\nprintf '%s\\n' \"$$\" > \"$ARCANA_TEST_HELPER_PID\"\nexec sleep 45\n",
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            _temp: temp,
            repository,
            helper,
            helper_pid,
        }
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_arcana"));
        command
            .args(arguments)
            .current_dir(&self.repository)
            .env_remove("ARCANA_STATE_DIR")
            .env_remove("LEXICON_ADAPTERS")
            .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
            .env("LEXICON_GO_SEMANTIC_HELPER", &self.helper)
            .env("ARCANA_TEST_HELPER_PID", &self.helper_pid);
        command
    }

    fn run(&self, arguments: &[&str]) {
        let output = self.command(arguments).output().unwrap();
        assert!(
            output.status.success(),
            "{arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn state(&self) -> PathBuf {
        arcana::managed::state_root(&self.repository)
    }

    fn add_go_source(&self) {
        fs::write(
            self.repository.join("go.mod"),
            "module example.com/fixture\n\ngo 1.22\n",
        )
        .unwrap();
        fs::write(self.repository.join("fixture.go"), "package fixture\n").unwrap();
    }

    fn cancel(&self, args: &[&str]) {
        let _ = fs::remove_file(&self.helper_pid);
        let mut cli = Running(
            self.command(args)
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let helper_pid = until("helper to start", Duration::from_secs(20), || {
            assert!(
                cli.0.try_wait().unwrap().is_none(),
                "{args:?} exited before starting its helper"
            );
            read_pid(&self.helper_pid)
        });
        assert!(
            Command::new("kill")
                .arg("-INT")
                .arg(cli.0.id().to_string())
                .status()
                .unwrap()
                .success()
        );
        let status = until("CLI to complete", Duration::from_secs(5), || {
            cli.0.try_wait().unwrap()
        });
        use std::io::Read;
        let mut stderr = String::new();
        cli.0
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        assert!(!status.success(), "{args:?}: {stderr}");
        assert!(stderr.contains("cancelled"), "{args:?}: {status}: {stderr}");
        until("helper to stop", Duration::from_secs(5), || {
            let status = Command::new("ps")
                .args(["-o", "stat=", "-p", &helper_pid.to_string()])
                .output()
                .unwrap();
            let status = String::from_utf8_lossy(&status.stdout);
            // An exited child may still be waiting for its process-table entry
            // to be reaped by the host environment.
            let state = status.trim_start();
            (state.is_empty() || state.starts_with('Z')).then_some(())
        });
    }
}

fn read_pid(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until<T>(expected: &str, timeout: Duration, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            start.elapsed() < timeout,
            "timed out waiting for {expected}"
        );
        thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn signal_cancels_frontend_without_publishing() {
    let fixture = Fixture::new();
    fixture.add_go_source();
    fixture.cancel(&["init", "--languages", "go"]);
    assert!(!fixture.state().join("CURRENT").exists());
    assert!(!fixture.state().join("config.json").exists());

    fixture.run(&["init", "--languages", "python"]);
    let pointer = fixture.state().join("CURRENT");
    let generation = fs::read(&pointer).unwrap();
    arcana::managed::config::update_enabled_languages_at(
        &fixture.repository,
        &fixture.state(),
        &["go".to_owned(), "python".to_owned()],
    )
    .unwrap();
    for command in ["scan", "rebuild"] {
        fixture.cancel(&[command]);
        assert_eq!(fs::read(&pointer).unwrap(), generation);
    }
}

#[test]
fn signal_cancels_explicit_consumer_replay_and_keeps_the_receipt() {
    let fixture = Fixture::new();
    fixture.run(&["init", "--languages", "python"]);
    let state = fixture.state();
    let generation = fs::read(state.join("CURRENT")).unwrap();
    fixture.run(&[
        "consumer",
        "add",
        "--name",
        "blocking",
        "--command",
        fixture.helper.to_str().unwrap(),
    ]);
    fixture.cancel(&["consumer", "run", "--name", "blocking"]);
    assert_eq!(fs::read(state.join("CURRENT")).unwrap(), generation);
    assert!(!state.join("consumer-state/blocking.json").exists());
    assert_eq!(
        fs::read_dir(state.join("consumer-pending"))
            .unwrap()
            .count(),
        1
    );
}
