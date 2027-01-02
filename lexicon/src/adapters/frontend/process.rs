use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::Duration;

use process_wrap::std::{ChildWrapper, CommandWrap};

const POLL: Duration = Duration::from_millis(5);

pub(crate) fn output(command: Command, cancelled: &dyn Fn() -> bool) -> io::Result<Output> {
    output_with_input(command, None, cancelled)
}

pub(crate) fn output_with_input(
    command: Command,
    input: Option<Vec<u8>>,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Output> {
    let captured = capture(command, input, read_all, read_all, cancelled)?;
    let (status, stdout) = captured.result?;
    Ok(Output {
        status,
        stdout,
        stderr: captured.stderr?,
    })
}

pub(super) struct Capture<T, E> {
    pub(super) result: io::Result<(ExitStatus, T)>,
    pub(super) stderr: io::Result<E>,
}

pub(super) fn capture<T: Send + 'static, E: Send + 'static>(
    mut command: Command,
    input: Option<Vec<u8>>,
    read_stdout: impl FnOnce(io::PipeReader) -> io::Result<T> + Send + 'static,
    read_stderr: impl FnOnce(io::PipeReader) -> io::Result<E> + Send + 'static,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Capture<T, E>> {
    check_cancelled(cancelled)?;
    let (stdout, out) = io::pipe()?;
    let (stderr, err) = io::pipe()?;
    command.stdout(out).stderr(err).stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = spawn(command, cancelled)?;
    let mut input = input
        .map(|bytes| write_input(&mut child, bytes))
        .transpose()?;
    let mut stdout = PipeTask::spawn(move || read_stdout(stdout))?;
    let stderr = PipeTask::spawn(move || read_stderr(stderr))?;

    let status = wait(&mut child, &mut input, &mut stdout, cancelled);
    // Close the process group before waiting for pipe EOF. Compiler workers
    // can inherit those handles even when the direct helper has exited.
    drop(child);
    check_cancelled(cancelled)?;
    let result = status.and_then(|status| {
        if let Some(input) = input {
            input.finish(cancelled)?;
        }
        stdout.finish(cancelled).map(|stdout| (status, stdout))
    });
    Ok(Capture {
        result,
        stderr: stderr.finish(cancelled),
    })
}

fn check_cancelled(cancelled: &dyn Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "adapter cancelled",
        ));
    }
    Ok(())
}

fn read_all(mut pipe: io::PipeReader) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}

struct Child(Box<dyn ChildWrapper>);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.start_kill();
        let _ = self.0.inner_mut().wait();
    }
}

fn spawn(command: Command, cancelled: &dyn Fn() -> bool) -> io::Result<Child> {
    let mut command = CommandWrap::from(command);
    #[cfg(windows)]
    command.wrap(process_wrap::std::JobObject);
    #[cfg(unix)]
    command.wrap(process_wrap::std::ProcessGroup::leader());
    // A newly created test helper may still be briefly busy on Unix.
    for _ in 0..4 {
        check_cancelled(cancelled)?;
        match command.spawn() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy => thread::sleep(POLL),
            other => return other.map(Child),
        }
    }
    check_cancelled(cancelled)?;
    command.spawn().map(Child)
}

fn write_input(child: &mut Child, bytes: Vec<u8>) -> io::Result<PipeTask<()>> {
    let mut pipe = child.0.stdin().take().expect("frontend stdin was piped");
    PipeTask::spawn(move || pipe.write_all(&bytes))
}

fn wait<T>(
    child: &mut Child,
    input: &mut Option<PipeTask<()>>,
    stdout: &mut PipeTask<T>,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<ExitStatus> {
    loop {
        check_cancelled(cancelled)?;
        if let Some(input) = input.as_mut() {
            input.poll()?;
        }
        stdout.poll()?;
        // Wait on the leader. JobObject waits for descendants as well.
        if let Some(status) = child.0.inner_mut().try_wait()? {
            return Ok(status);
        }
        thread::sleep(POLL);
    }
}

struct PipeTask<T> {
    result: Receiver<io::Result<T>>,
    completed: Option<T>,
}

impl<T> PipeTask<T> {
    fn spawn(task: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<Self>
    where
        T: Send + 'static,
    {
        let (send, result) = mpsc::sync_channel(1);
        thread::Builder::new().spawn(move || {
            let _ = send.send(task());
        })?;
        Ok(Self {
            result,
            completed: None,
        })
    }

    fn poll(&mut self) -> io::Result<()> {
        if self.completed.is_none() {
            match self.result.try_recv() {
                Ok(result) => self.completed = Some(result?),
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => {
                    return Err(io::Error::other("frontend pipe worker stopped"));
                }
            }
        }
        Ok(())
    }

    fn finish(self, cancelled: &dyn Fn() -> bool) -> io::Result<T> {
        if let Some(value) = self.completed {
            return Ok(value);
        }
        loop {
            check_cancelled(cancelled)?;
            match self.result.recv_timeout(POLL) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(error) => return Err(io::Error::other(error)),
            }
        }
    }
}
