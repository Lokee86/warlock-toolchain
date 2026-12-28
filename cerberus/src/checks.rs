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
) -> Result<Value> {
    for (index, check) in checks.iter().enumerate() {
        let mut started = false;
        let mut run = || {
            let cwd = checkout.pin_cwd(&check.cwd)?;
            guard()?;
            let (mut child, pipe) = spawn(check, &cwd.path).map_err(|e| {
                Failure::new(
                    "launch_error",
                    format!("Could not start check {}: {e}", index + 1),
                )
            })?;
            started = true;
            drop(cwd);
            collect(&mut *child, pipe, guard, timeout)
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

fn spawn(check: &Check, cwd: &Path) -> io::Result<(Box<dyn ChildWrapper>, io::PipeReader)> {
    let (reader, writer) = io::pipe()?;
    let executable = Path::new(&check.argv[0]);
    let mut command = Command::new(if executable.components().count() > 1 {
        cwd.join(executable)
    } else {
        executable.to_path_buf()
    });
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

fn collect(
    child: &mut dyn ChildWrapper,
    pipe: io::PipeReader,
    guard: &dyn Fn() -> Result<()>,
    timeout: Duration,
) -> Result<(ExitStatus, Output)> {
    let (send, receive) = mpsc::sync_channel(1);
    let start = Instant::now();
    let reader = thread::Builder::new()
        .name("cerberus-output".into())
        // On cancellation the caller may already have dropped the receiver.
        .spawn(move || send.send(capture(pipe)))
        .map_err(|e| Failure::io("check output", e));
    let finished = reader
        .and_then(|_| wait(child, start, guard, timeout))
        .and_then(|status| {
            let output = receive
                .recv_timeout(CLEANUP)
                .map_err(|_| Failure::new("cleanup_error", "Check output remained open.".into()))?
                .map_err(|e| Failure::io("check output", e))?;
            guard()?;
            Ok((status, output))
        });
    finished.map_err(|mut e| {
        if !stop(child) || e.code == "cleanup_error" {
            e.result["cleanup_uncertain"] = json!(true);
        }
        e
    })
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

fn stop(child: &mut dyn ChildWrapper) -> bool {
    if child.start_kill().is_err() {
        return false;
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
