use std::env;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use cerberus::{Failure, MAX_REQUEST_BYTES};
use serde_json::{Value, json};

const USAGE: &str = "Usage: cerberus apply --repo <checkout>\nRead JSON from stdin with edits and either checks or verify_write: true.";
static CANCELLED: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let op = args.next();
    #[cfg(unix)]
    if op.as_deref() == Some(std::ffi::OsStr::new("__cerberus_exec")) {
        return launch_pinned(args);
    }
    match op.as_deref().and_then(|v| v.to_str()) {
        Some("--version" | "-V" | "version") => {
            println!(
                "cerberus {}",
                option_env!("CERBERUS_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
            );
            return ExitCode::SUCCESS;
        }
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("apply") => {}
        _ => return emit(Err(Failure::invalid(USAGE))),
    }
    let root = match (args.next(), args.next(), args.next()) {
        (Some(flag), Some(path), None) if flag == "--repo" && !path.is_empty() => {
            PathBuf::from(path)
        }
        _ => return emit(Err(Failure::invalid(USAGE))),
    };
    emit(apply(root))
}

// The launcher receives a directory on stdin, a launch-status pipe on stdout,
// and the combined check output pipe on stderr. The status descriptor closes
// on exec; errors are returned before exiting.
#[cfg(unix)]
fn launch_pinned(mut args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    use std::io::Write;
    use std::os::fd::AsFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let stdout = io::stdout();
    let mut status = match stdout.as_fd().try_clone_to_owned() {
        Ok(fd) => std::fs::File::from(fd),
        Err(error) => {
            let _ = writeln!(stdout.lock(), "{error}");
            return ExitCode::from(127);
        }
    };
    let result = (|| -> io::Result<std::convert::Infallible> {
        let program = args
            .next()
            .ok_or_else(|| io::Error::other("Missing check program"))?;
        rustix::process::fchdir(io::stdin().as_fd())?;
        let output = io::stderr().as_fd().try_clone_to_owned()?;
        status.write_all(b"cerberus-exec-v1\n")?;
        let error = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(std::fs::File::from(output)))
            .exec();
        Err(error)
    })();
    // A successful exec replaces this process. Only failures reach this point.
    let Err(error) = result;
    let _ = writeln!(status, "{error}");
    ExitCode::from(127)
}

fn apply(root: PathBuf) -> Result<Value, Failure> {
    let mut input = Vec::new();
    io::stdin()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut input)
        .map_err(|_| Failure::invalid("Could not read the request."))?;
    if input.len() > MAX_REQUEST_BYTES {
        return Err(Failure::invalid("Request exceeds 8 MiB."));
    }
    #[cfg(target_os = "macos")]
    let call = cerberus::prepare_bytes_with_launcher(
        &root,
        &input,
        &env::current_exe().map_err(|_| Failure::invalid("Could not locate Cerberus launcher."))?,
    )?;
    #[cfg(not(target_os = "macos"))]
    let call = cerberus::prepare_bytes(&root, &input)?;
    ctrlc::set_handler(|| CANCELLED.store(true, Ordering::SeqCst))
        .map_err(|_| Failure::invalid("Could not install interruption handler."))?;
    call.execute(|| true, || CANCELLED.load(Ordering::SeqCst))
}

fn emit(outcome: Result<Value, Failure>) -> ExitCode {
    let (value, code) = match outcome {
        Ok(value) => {
            let passed = matches!(value["verification"].as_str(), Some("passed" | "written"));
            (value, if passed { 0 } else { 1 })
        }
        Err(error) => {
            let mut result = error.result;
            result["error"] = json!({"code": error.code, "message": error.message});
            (result, 2)
        }
    };
    println!("{value}");
    ExitCode::from(code)
}
