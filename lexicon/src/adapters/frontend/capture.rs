use std::io::{self, Read};

const MAX_STDERR_BYTES: usize = 16 * 1024;

#[derive(Default)]
pub(crate) struct StderrCapture {
    bytes: Vec<u8>,
    truncated: bool,
}

pub(crate) fn stderr_suffix(stderr: &StderrCapture) -> String {
    if stderr.bytes.is_empty() {
        return String::new();
    }
    let mut text = String::from_utf8_lossy(&stderr.bytes).trim().to_owned();
    if stderr.truncated {
        text.push_str(" [truncated]");
    }
    format!(": {text}")
}

pub(crate) fn replay_stderr(stderr: &StderrCapture) {
    if stderr.bytes.is_empty() {
        return;
    }
    eprint!("{}", String::from_utf8_lossy(&stderr.bytes));
    if stderr.truncated {
        eprintln!("[lexicon-perf] frontend_stderr_truncated=1");
    } else if !stderr.bytes.ends_with(b"\n") {
        eprintln!();
    }
}

pub(super) fn read_stderr(mut stderr: io::PipeReader) -> io::Result<StderrCapture> {
    let mut result = StderrCapture::default();
    let mut buffer = [0_u8; 4096];
    loop {
        let count = stderr.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        let remaining = MAX_STDERR_BYTES.saturating_sub(result.bytes.len());
        result
            .bytes
            .extend_from_slice(&buffer[..count.min(remaining)]);
        result.truncated |= count > remaining;
    }
    Ok(result)
}
