use std::io;
use std::process::ExitCode;

use pitlord_cli::{diagnostics, run_with_writers};

fn main() -> ExitCode {
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    let json_diag = diagnostics::json_diagnostics_enabled(&cli_args);
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    match run_with_writers(&cli_args, &mut stdout, &mut stderr) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            let code = diagnostics::emit_error(
                &mut stderr,
                cli_args
                    .first()
                    .filter(|s| !s.starts_with('-'))
                    .map(String::as_str),
                &err,
                json_diag,
            );
            ExitCode::from(code)
        }
    }
}
