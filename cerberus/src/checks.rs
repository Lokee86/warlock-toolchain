use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use process_wrap::std::{ChildWrapper, CommandWrap, KillOnDrop};
use serde_json::{Value, json};

use crate::{
    checkout::Checkout,
    outcome::{Failure, Result},
    request::Check,
};

const POLL: Duration = Duration::from_millis(20);
const CLEANUP: Duration = Duration::from_secs(2);
const HALF: usize = 2045;

pub(crate) fn run(
    checkout: &mut Checkout,
    checks: &[Check],
    guard: &dyn Fn() -> Result<()>,
    timeout: Duration,
    mut result: Value,
    #[cfg(target_os = "macos")] launcher: &Launcher,
) -> Result<Value> {
    for (index, check) in checks.iter().enumerate() {
        let mut started = false;
        let mut run = || {
            let cwd = checkout.pin_cwd(&check.cwd)?;
            guard()?;
            let start = Instant::now();
            let launch_error = |e| {
                Failure::new(
                    "launch_error",
                    format!("Could not start check {}: {e}", index + 1),
                )
            };
            #[cfg(not(target_os = "macos"))]
            let (child, pipe) = spawn(check, &cwd.path).map_err(launch_error)?;
            #[cfg(not(target_os = "macos"))]
            drop(cwd);
            #[cfg(target_os = "macos")]
            let (mut child, pipe, status) =
                spawn_macos(check, cwd, launcher).map_err(launch_error)?;
            #[cfg(target_os = "macos")]
            handoff(&mut *child, status, guard, start, timeout)?;
            started = true;
            collect(child, pipe, guard, timeout, start)
        };
        let outcome = run();
        result["checks_run"] = json!(index + usize::from(started));
        let (exit, output) = outcome.map_err(|mut e| {
            result["check"] = json!(index + 1);
            result["verification"] = json!("error");
            result["phase"] = json!("verify");
            if let Some(uncertain) = e.result.get("cleanup_uncertain") {
                result["cleanup_uncertain"] = uncertain.clone();
            }
            e.result = result.clone();
            e
        })?;
        if !exit.success() {
            result["verification"] = json!("failed");
            result["check"] = json!(index + 1);
            result["exit_code"] = json!(exit.code());
            result["diagnostic"] = json!(output.text);
            result["truncated"] = json!(output.truncated);
            break;
        }
    }
    Ok(result)
}

#[cfg(not(target_os = "macos"))]
fn spawn(check: &Check, cwd: &Path) -> io::Result<(Box<dyn ChildWrapper>, io::PipeReader)> {
    let (reader, writer) = io::pipe()?;
    let executable = Path::new(&check.argv[0]);
    // Linux changes to the pinned directory before exec. The descriptor used
    // for that chdir closes on exec, so a script interpreter must reopen the
    // original relative name from its working directory.
    let mut command = Command::new(
        if cfg!(target_os = "linux") || executable.components().count() <= 1 {
            executable.to_path_buf()
        } else {
            cwd.join(executable)
        },
    );
    command
        .current_dir(cwd)
        .args(&check.argv[1..])
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let mut cmd = CommandWrap::from(command);
    #[cfg(windows)]
    cmd.wrap(process_wrap::std::JobObject);
    #[cfg(unix)]
    cmd.wrap(process_wrap::std::ProcessGroup::leader());
    let child = cmd.wrap(KillOnDrop).spawn()?;
    Ok((child, reader))
}

#[cfg(target_os = "macos")]
pub(crate) struct Launcher {
    path: std::path::PathBuf,
    identity: (u64, u64),
}

#[cfg(target_os = "macos")]
impl Launcher {
    pub fn new(explicit: Option<&Path>, checkout: &Path) -> Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let candidate = match explicit {
            Some(path) if path.is_absolute() => path.to_owned(),
            Some(_) => return Err(Failure::invalid("Launcher path must be absolute.")),
            None => std::env::current_exe()
                .map_err(|e| Failure::io("launcher", e))?
                .with_file_name("cerberus"),
        };
        let path = candidate
            .canonicalize()
            .map_err(|e| Failure::io("launcher", e))?;
        if path.starts_with(checkout) {
            return Err(Failure::invalid(
                "The trusted launcher must be outside the checkout.",
            ));
        }
        let meta = std::fs::metadata(&path).map_err(|e| Failure::io("launcher", e))?;
        if !meta.is_file() {
            return Err(Failure::invalid(
                "The trusted launcher must be a regular file.",
            ));
        }
        Ok(Self {
            path,
            identity: (meta.dev(), meta.ino()),
        })
    }

    pub(crate) fn verify(&self) -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(&self.path)?;
        if !meta.is_file() || (meta.dev(), meta.ino()) != self.identity {
            return Err(io::Error::other("Trusted launcher changed"));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn spawn_macos(
    check: &Check,
    cwd: crate::checkout::PinnedCwd,
    launcher: &Launcher,
) -> io::Result<(Box<dyn ChildWrapper>, io::PipeReader, io::PipeReader)> {
    launcher.verify()?;
    let (output, output_writer) = io::pipe()?;
    let (status, status_writer) = io::pipe()?;
    let mut command = Command::new(&launcher.path);
    command
        .arg("__cerberus_exec")
        .args(&check.argv)
        .stdin(Stdio::from(cwd.into_file()))
        .stdout(status_writer)
        .stderr(output_writer);
    let mut command = CommandWrap::from(command);
    command.wrap(process_wrap::std::ProcessGroup::leader());
    let child = command.wrap(KillOnDrop).spawn()?;
    Ok((child, output, status))
}

#[cfg(target_os = "macos")]
fn handoff(
    child: &mut dyn ChildWrapper,
    status: io::PipeReader,
    guard: &dyn Fn() -> Result<()>,
    start: Instant,
    timeout: Duration,
) -> Result<()> {
    let (send, receive) = mpsc::sync_channel(1);
    let reader = thread::Builder::new()
        .name("cerberus-launch".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let result = status.take(4097).read_to_end(&mut bytes).map(|_| bytes);
            let _ = send.send(result);
        })
        .map_err(|e| Failure::io("launcher", e));
    let outcome = reader.and_then(|_| {
        loop {
            guard()?;
            if start.elapsed() >= timeout {
                break Err(Failure::new(
                    "timeout",
                    "Check timed out during launch.".into(),
                ));
            }
            match receive.recv_timeout(POLL.min(timeout.saturating_sub(start.elapsed()))) {
                Ok(Ok(bytes)) if bytes == b"cerberus-exec-v1\n" => break Ok(()),
                Ok(Ok(bytes)) => {
                    break Err(Failure::new(
                        "launch_error",
                        format!("Check launcher failed: {}", String::from_utf8_lossy(&bytes)),
                    ));
                }
                Ok(Err(error)) => break Err(Failure::io("launcher", error)),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break Err(Failure::new(
                        "launch_error",
                        "Check launcher disconnected.".into(),
                    ));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
    });
    outcome.map_err(|mut error| {
        if !stop(child) {
            error.result["cleanup_uncertain"] = json!(true);
        }
        error
    })
}

fn collect(
    mut child: Box<dyn ChildWrapper>,
    pipe: io::PipeReader,
    guard: &dyn Fn() -> Result<()>,
    timeout: Duration,
    start: Instant,
) -> Result<(ExitStatus, Output)> {
    let (send, receive) = mpsc::sync_channel(1);
    let reader = thread::Builder::new()
        .name("cerberus-output".into())
        // On cancellation the caller may already have dropped the receiver.
        .spawn(move || send.send(capture(pipe)))
        .map_err(|e| Failure::io("check output", e));
    // Poll the direct check, not its whole process group or Windows job.
    let status =
        match reader.and_then(|_| wait(child.inner_mut().inner_mut(), start, guard, timeout)) {
            Ok(status) => status,
            Err(mut e) => {
                if !stop(&mut *child) {
                    e.result["cleanup_uncertain"] = json!(true);
                    reap_in_background(child);
                }
                return Err(e);
            }
        };
    // KillOnDrop closes helpers that inherited the pipe before waiting for EOF.
    // Bound the group/job cleanup so a wedged descendant cannot block drain.
    match cleanup_group(&mut *child, start, guard, timeout) {
        Ok(true) => drop(child),
        Ok(false) => {
            reap_in_background(child);
            let mut e = Failure::new(
                "cleanup_error",
                "Check descendants did not exit during cleanup.".into(),
            );
            e.result["cleanup_uncertain"] = json!(true);
            return Err(e);
        }
        Err(mut e) => {
            reap_in_background(child);
            e.result["cleanup_uncertain"] = json!(true);
            return Err(e);
        }
    }
    let output = drain_output(&receive, guard, timeout, start).map_err(|mut e| {
        e.result["cleanup_uncertain"] = json!(true);
        e
    })?;
    guard()?;
    Ok((status, output))
}

fn drain_output(
    receive: &mpsc::Receiver<io::Result<Output>>,
    guard: &dyn Fn() -> Result<()>,
    timeout: Duration,
    start: Instant,
) -> Result<Output> {
    let draining = Instant::now();
    loop {
        guard()?;
        let time_left = timeout.saturating_sub(start.elapsed());
        if time_left.is_zero() {
            return Err(Failure::new("timeout", "Check timed out.".into()));
        }
        let cleanup_left = CLEANUP.saturating_sub(draining.elapsed());
        if cleanup_left.is_zero() {
            return Err(Failure::new(
                "cleanup_error",
                "Check output remained open.".into(),
            ));
        }
        match receive.recv_timeout(POLL.min(time_left).min(cleanup_left)) {
            Ok(output) => {
                if start.elapsed() >= timeout {
                    return Err(Failure::new("timeout", "Check timed out.".into()));
                }
                return output.map_err(|e| Failure::io("check output", e));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Failure::new(
                    "cleanup_error",
                    "Check output capture disconnected.".into(),
                ));
            }
        }
    }
}

fn wait(
    child: &mut dyn ChildWrapper,
    start: Instant,
    guard: &dyn Fn() -> Result<()>,
    timeout: Duration,
) -> Result<ExitStatus> {
    loop {
        guard()?;
        if let Some(status) = child.try_wait().map_err(|e| Failure::io("check", e))? {
            return Ok(status);
        }
        if start.elapsed() >= timeout {
            return Err(Failure::new("timeout", "Check timed out.".into()));
        }
        thread::sleep(POLL.min(timeout.saturating_sub(start.elapsed())));
    }
}

#[cfg(windows)]
fn cleanup_group(
    child: &mut dyn ChildWrapper,
    start: Instant,
    guard: &dyn Fn() -> Result<()>,
    timeout: Duration,
) -> Result<bool> {
    if child.start_kill().is_err() {
        return Ok(matches!(child.try_wait(), Ok(Some(_))));
    }
    let cleanup_start = Instant::now();
    loop {
        guard()?;
        match child.try_wait() {
            Ok(Some(_)) => return Ok(true),
            Ok(None) => {}
            Err(_) => return Ok(false),
        }
        let time_left = timeout.saturating_sub(start.elapsed());
        if time_left.is_zero() {
            return Err(Failure::new("timeout", "Check timed out.".into()));
        }
        let cleanup_left = CLEANUP.saturating_sub(cleanup_start.elapsed());
        if cleanup_left.is_zero() {
            return Ok(false);
        }
        thread::sleep(POLL.min(time_left).min(cleanup_left));
    }
}

#[cfg(unix)]
fn cleanup_group(
    child: &mut dyn ChildWrapper,
    start: Instant,
    guard: &dyn Fn() -> Result<()>,
    timeout: Duration,
) -> Result<bool> {
    // Once the leader was reaped directly, ProcessGroup::try_wait() returns
    // Ok(None) on ECHILD. Poll killpg(pgid, SIGKILL) until ESRCH confirms the
    // process group is empty.
    let esrch = rustix::io::Errno::SRCH.raw_os_error();
    let cleanup_start = Instant::now();
    loop {
        guard()?;
        match child.start_kill() {
            Err(e) if e.raw_os_error() == Some(esrch) => return Ok(true),
            Err(_) => return Ok(false),
            Ok(()) => {
                let _ = child.try_wait();
            }
        }
        let time_left = timeout.saturating_sub(start.elapsed());
        if time_left.is_zero() {
            return Err(Failure::new("timeout", "Check timed out.".into()));
        }
        let cleanup_left = CLEANUP.saturating_sub(cleanup_start.elapsed());
        if cleanup_left.is_zero() {
            return Ok(false);
        }
        thread::sleep(POLL.min(time_left).min(cleanup_left));
    }
}

fn reap_in_background(child: Box<dyn ChildWrapper>) {
    // KillOnDrop::drop can wait indefinitely on a wedged child, so hand it to
    // a detached reaper thread instead of blocking the caller.
    let (send, receive) = mpsc::sync_channel::<Box<dyn ChildWrapper>>(1);
    if thread::Builder::new()
        .name("cerberus-reaper".into())
        .spawn(move || {
            if let Ok(child) = receive.recv() {
                drop(child);
            }
        })
        .is_err()
    {
        // Leak rather than risk an unbounded drop on this thread.
        std::mem::forget(child);
    } else if let Err(mpsc::SendError(child)) = send.send(child) {
        std::mem::forget(child);
    }
}

fn stop(child: &mut dyn ChildWrapper) -> bool {
    if child.start_kill().is_err() {
        // An already-empty process group can fail start_kill on Unix.
        return matches!(child.try_wait(), Ok(Some(_)));
    }
    let start = Instant::now();
    while start.elapsed() < CLEANUP {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => thread::sleep(POLL),
            Err(_) => return false,
        }
    }
    false
}

struct Output {
    text: String,
    truncated: bool,
}

// Drain both streams through a single pipe while keeping only the diagnosis and summary.
fn capture(mut pipe: impl Read) -> io::Result<Output> {
    let mut head = Vec::with_capacity(HALF);
    let mut tail = std::collections::VecDeque::<u8>::with_capacity(HALF);
    let mut buffer = [0u8; 8192];
    let mut truncated = false;
    loop {
        let n = pipe.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        let split = n.min(HALF - head.len());
        head.extend_from_slice(&buffer[..split]);
        let excess = (tail.len() + n - split).saturating_sub(HALF);
        truncated |= excess > 0;
        tail.drain(..excess.min(tail.len()));
        tail.extend(&buffer[split.max(n.saturating_sub(HALF))..n]);
    }
    if truncated {
        head.extend_from_slice(b"\n...\n");
    }
    head.extend(tail);
    let mut text = String::from_utf8_lossy(&head).into_owned();
    text.retain(|c| c == '\n' || c == '\t' || !c.is_control());
    if text.len() > 4096 {
        // Lossy conversion can expand invalid UTF-8. Bound the final bytes, too.
        let start = (0..=HALF)
            .rev()
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(0);
        let end = (text.len() - HALF..text.len())
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(text.len());
        text.replace_range(start..end, "\n...\n");
        truncated = true;
    }
    Ok(Output {
        text: text.trim().to_owned(),
        truncated,
    })
}

#[test]
fn invalid_utf8_does_not_defeat_the_capture_limit() {
    let bytes = vec![0xff; 5000];
    let output = capture(bytes.as_slice()).unwrap();
    assert!(output.truncated && output.text.len() <= 4096);
}

#[test]
fn open_check_output_is_still_subject_to_the_check_deadline() {
    let (_keep_open, receive) = mpsc::sync_channel(1);
    let timeout = Duration::from_millis(20);
    let expired = Instant::now() - timeout;
    let error = drain_output(&receive, &|| Ok(()), timeout, expired)
        .err()
        .expect("an expired check cannot wait for output");
    assert_eq!(error.code, "timeout");
}

#[test]
fn output_drain_polls_authorization_while_the_pipe_is_open() {
    let (_keep_open, receive) = mpsc::sync_channel(1);
    let polls = std::cell::Cell::new(0);
    let guard = || {
        polls.set(polls.get() + 1);
        if polls.get() == 1 {
            Ok(())
        } else {
            Err(Failure::new("access_denied", "Grant revoked.".into()))
        }
    };
    let error = drain_output(&receive, &guard, Duration::from_secs(4), Instant::now())
        .err()
        .expect("an open pipe must not hide revocation");
    assert_eq!(error.code, "access_denied");
}
