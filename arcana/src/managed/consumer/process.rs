use process_wrap::std::{ChildWrapper, CommandWrap, KillOnDrop};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::managed::api::error::ArcanaError;

use super::{definition::ConsumerDefinition, state::ConsumerSuccessState};

pub const DEFAULT_CONSUMER_TIMEOUT: Duration = Duration::from_secs(30 * 60);

pub(super) fn invoke(
    definition: &ConsumerDefinition,
    repository: &Path,
    state_root: &Path,
    delivery: &ConsumerSuccessState,
    output: Option<&mut dyn Write>,
    restrict_environment: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ArcanaError> {
    if cancelled() {
        return Err(ArcanaError::new("consumer cancelled"));
    }
    let (reader, writer) = io::pipe()?;
    let mut command = Command::new(&definition.command);
    if restrict_environment {
        command
            .env_clear()
            .envs(std::env::vars_os().filter(|(key, _)| {
                const PRESERVED: &[&str] = &[
                    "PATH",
                    "SYSTEMROOT",
                    "WINDIR",
                    "COMSPEC",
                    "PATHEXT",
                    "HOME",
                    "USERPROFILE",
                    "TMP",
                    "TEMP",
                    "TMPDIR",
                    "LANG",
                    "LC_ALL",
                    "CARGO_HOME",
                    "RUSTUP_HOME",
                    "JAVA_HOME",
                    "DOTNET_ROOT",
                    "GOROOT",
                    "GOPATH",
                ];
                PRESERVED
                    .iter()
                    .any(|name| key.to_string_lossy().eq_ignore_ascii_case(name))
            }));
        command.stdin(Stdio::null());
    }
    command
        .args(&definition.args)
        .current_dir(repository)
        .env("ARCANA_REPOSITORY", repository)
        .env("ARCANA_STATE_ROOT", state_root)
        .env("ARCANA_SNAPSHOT_ID", &delivery.snapshot_id)
        .env("ARCANA_GENERATION", &delivery.generation)
        .env("ARCANA_DELIVERY_ID", &delivery.delivery_id)
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let mut command = CommandWrap::from(command);
    #[cfg(windows)]
    command.wrap(process_wrap::std::JobObject);
    #[cfg(unix)]
    command.wrap(process_wrap::std::ProcessGroup::leader());
    let child = command.wrap(KillOnDrop).spawn().map_err(|error| {
        ArcanaError::new(format!("start consumer {}: {error}", definition.command))
    })?;
    drop(command);
    let captured = wait_for_output(child, timeout_for(definition), reader, cancelled)?;
    if let Some(output) = output
        && !captured.is_empty()
    {
        output.write_all(&captured)?;
        if !captured.ends_with(b"\n") {
            output.write_all(b"\n")?;
        }
    }
    Ok(())
}

pub fn timeout_for(definition: &ConsumerDefinition) -> Duration {
    if definition.timeout_nanos == 0 {
        DEFAULT_CONSUMER_TIMEOUT
    } else {
        Duration::from_nanos(definition.timeout_nanos)
    }
}

fn wait_for_output(
    mut child: Box<dyn ChildWrapper>,
    timeout: Duration,
    reader: io::PipeReader,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u8>, ArcanaError> {
    let start = Instant::now();
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new().spawn(move || {
        let _ = send.send(read_capture(reader));
    })?;
    let failure = loop {
        if cancelled() {
            return Err(ArcanaError::new("consumer cancelled"));
        }
        // Wait for the direct process. A lingering descendant may otherwise
        // keep the job and its pipe open long after the consumer exits.
        if let Some(status) = child.inner_mut().inner_mut().try_wait()? {
            break (!status.success()).then(|| status.to_string());
        }
        if start.elapsed() >= timeout {
            break Some("context deadline exceeded".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // KillOnDrop closes the whole job / process group before waiting for EOF.
    drop(child);
    let captured = receive
        .recv_timeout(Duration::from_secs(2))
        .map_err(|error| ArcanaError::new(format!("read consumer output: {error}")))??;
    if let Some(message) = failure {
        return Err(ArcanaError::new(format!(
            "{message}: {}",
            String::from_utf8_lossy(&captured).trim()
        )));
    }
    Ok(captured)
}

fn read_capture(mut reader: impl Read) -> io::Result<Vec<u8>> {
    const LIMIT: usize = 64 * 1024;
    let mut data = Vec::new();
    reader
        .by_ref()
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut data)?;
    if data.len() > LIMIT {
        data.truncate(LIMIT);
        data.extend_from_slice(b"\n[consumer output truncated]\n");
        io::copy(&mut reader, &mut io::sink())?;
    }
    Ok(data)
}
