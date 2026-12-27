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

fn apply(root: PathBuf) -> Result<Value, Failure> {
    let mut input = Vec::new();
    io::stdin()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut input)
        .map_err(|_| Failure::invalid("Could not read the request."))?;
    if input.len() > MAX_REQUEST_BYTES {
        return Err(Failure::invalid("Request exceeds 8 MiB."));
    }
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
