use std::io;

use crate::protocol::{ProtocolError, ProtocolSnapshot, serve_jsonl};

use crate::cli::ProtocolCommand;

pub fn run_protocol(command: &ProtocolCommand) -> Result<(), ProtocolError> {
    let (path, pin) = command.selection.open().map_err(ProtocolError::Io)?;
    let snapshot = match pin.as_ref() {
        Some(selected) => selected.protocol()?,
        None => ProtocolSnapshot::open(&path)?,
    };
    let stdin = io::stdin();
    let stdout = io::stdout();
    serve_jsonl(&snapshot, stdin.lock(), stdout.lock())
}
