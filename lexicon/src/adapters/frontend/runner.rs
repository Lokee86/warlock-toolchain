use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use serde::{Serialize, de::DeserializeOwned};

use crate::adapters::AdapterError;

use super::capture::{read_stderr, replay_stderr, stderr_suffix};

// Keep frontend IPC bounded while allowing measured multi-module repository responses.
const MAX_RESPONSE_BYTES: u64 = 128 * 1024 * 1024;

pub(crate) trait ProtocolResponse {
    fn protocol_version(&self) -> u32;
}

#[derive(Debug, Clone)]
pub(crate) struct FrontendRunner {
    candidates: Vec<PathBuf>,
    prefix_args: Vec<OsString>,
    environment_override: Option<String>,
    metric_namespace: Option<String>,
}

impl FrontendRunner {
    pub(crate) fn discover(
        adapter_root: &Path,
        directory: &str,
        executable: &str,
        environment: &str,
        metric_namespace: &str,
    ) -> Self {
        let executable = executable_name(executable);
        let mut candidates = Vec::new();
        if let Some(value) = std::env::var_os(environment).filter(|value| !value.is_empty()) {
            let path = PathBuf::from(value);
            let path = super::super::fingerprint::find_executable(&path).unwrap_or(path);
            candidates.push(path);
        }
        candidates.push(adapter_root.join(directory).join(&executable));
        candidates.push(adapter_root.join(&executable));
        if let Ok(current) = std::env::current_exe()
            && let Some(parent) = current.parent()
        {
            candidates.push(parent.join(&executable));
        }
        Self {
            candidates,
            prefix_args: Vec::new(),
            environment_override: Some(environment.to_owned()),
            metric_namespace: Some(metric_namespace.to_owned()),
        }
    }

    #[cfg(test)]
    pub(crate) fn explicit(program: PathBuf, prefix_args: Vec<OsString>) -> Self {
        Self {
            candidates: vec![program],
            prefix_args,
            environment_override: None,
            metric_namespace: None,
        }
    }

    pub(crate) fn run_json<Request, Response>(
        &self,
        current_dir: &Path,
        arguments: &[OsString],
        environment: &BTreeMap<OsString, OsString>,
        expected_protocol: u32,
        request: &Request,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Response, AdapterError>
    where
        Request: Serialize,
        Response: DeserializeOwned + ProtocolResponse + Send + 'static,
    {
        let mut request = serde_json::to_vec(request)
            .map_err(|error| AdapterError::new(format!("encode frontend request: {error}")))?;
        let request_bytes = request.len() as u64;
        request.push(b'\n');
        let profile = crate::perf::enabled() && self.metric_namespace.is_some();
        let ipc_started = profile.then(Instant::now);
        let program = self.resolve()?;
        let mut command = Command::new(&program);
        command
            .args(&self.prefix_args)
            .args(arguments)
            .envs(environment)
            .current_dir(current_dir);
        let captured = super::process::capture(
            command,
            Some(request),
            move |stdout| read_response::<Response>(stdout, expected_protocol, profile),
            read_stderr,
            cancelled,
        )
        .map_err(|error| {
            AdapterError::new(format!(
                "start semantic frontend {}: {error}",
                program.display()
            ))
        })?;
        let stderr = captured.stderr.unwrap_or_default();
        let (status, decoded) = captured
            .result
            .map_err(|error| AdapterError::new(format!("{error}{}", stderr_suffix(&stderr))))?;
        if !status.success() {
            return Err(AdapterError::new(format!(
                "semantic frontend exited with {status}{}",
                stderr_suffix(&stderr)
            )));
        }
        if let (Some(namespace), Some(ipc_started), Some(decode_elapsed)) = (
            self.metric_namespace.as_deref(),
            ipc_started,
            decoded.elapsed,
        ) {
            replay_stderr(&stderr);
            let ipc_stage = format!("{namespace}.helper.ipc");
            crate::perf::emit(
                &ipc_stage,
                ipc_started.elapsed(),
                &[
                    ("helper_request_bytes", request_bytes),
                    ("helper_response_bytes", decoded.bytes),
                ],
            );
            let decode_stage = format!("{namespace}.frontend_response_decode");
            crate::perf::emit(
                &decode_stage,
                decode_elapsed,
                &[("helper_response_bytes", decoded.bytes)],
            );
        }
        Ok(decoded.response)
    }

    pub(crate) fn resolve(&self) -> Result<PathBuf, AdapterError> {
        self.candidates
            .iter()
            .find(|candidate| candidate.is_file())
            .and_then(|candidate| std::path::absolute(candidate).ok())
            .ok_or_else(|| {
                let checked = self
                    .candidates
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let override_hint = self
                    .environment_override
                    .as_deref()
                    .map(|name| format!("; set {name} to an explicit frontend path"))
                    .unwrap_or_default();
                AdapterError::new(format!(
                    "semantic frontend executable not found; install the packaged frontend{override_hint}; checked {checked}"
                ))
            })
    }
}

struct Decoded<Response> {
    response: Response,
    bytes: u64,
    elapsed: Option<Duration>,
}

fn read_response<Response: DeserializeOwned + ProtocolResponse>(
    pipe: io::PipeReader,
    expected_protocol: u32,
    profile: bool,
) -> io::Result<Decoded<Response>> {
    let mut reader = BufReader::new(pipe);
    let mut frame = Vec::new();
    reader
        .by_ref()
        .take(MAX_RESPONSE_BYTES + 1)
        .read_until(b'\n', &mut frame)
        .map_err(|error| io::Error::other(format!("read semantic frontend response: {error}")))?;
    if frame.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(io::Error::other(
            "semantic frontend response frame is too large",
        ));
    }
    while matches!(frame.last(), Some(b'\n' | b'\r')) {
        frame.pop();
    }
    if frame.is_empty() {
        return Err(io::Error::other("semantic frontend returned no response"));
    }
    let decode_started = profile.then(Instant::now);
    let response: Response = serde_json::from_slice(&frame)
        .map_err(|error| io::Error::other(format!("decode semantic frontend response: {error}")))?;
    let version = response.protocol_version();
    if version != expected_protocol {
        return Err(io::Error::other(format!(
            "semantic frontend protocol mismatch: got {version}, expected {expected_protocol}"
        )));
    }
    Ok(Decoded {
        response,
        bytes: frame.len() as u64,
        elapsed: decode_started.map(|started| started.elapsed()),
    })
}

fn executable_name(name: &str) -> OsString {
    let mut value = OsString::from(name);
    value.push(std::env::consts::EXE_SUFFIX);
    value
}
