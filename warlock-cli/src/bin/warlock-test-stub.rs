//! Cross-platform stand-in for toolchain binaries in `warlock-cli`
//! integration tests. Copied under a tool's file name, it records each
//! invocation to `WARLOCK_STUB_LOG` and emits env-configured output:
//! `WARLOCK_STUB_STDOUT[_<TOOL>]` / `WARLOCK_STUB_STDERR[_<TOOL>]` /
//! `WARLOCK_STUB_EXIT[_<TOOL>]`, where `<TOOL>` is the uppercased file
//! stem with `-` replaced by `_`.

use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::process::ExitCode;

fn tool_name() -> String {
    env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "stub".to_owned())
}

fn scoped_var(tool: &str, key: &str) -> Option<String> {
    env::var(format!("WARLOCK_STUB_{key}_{tool}"))
        .ok()
        .or_else(|| env::var(format!("WARLOCK_STUB_{key}")).ok())
}

fn main() -> ExitCode {
    let tool = tool_name();
    let env_key = tool.to_uppercase().replace('-', "_");
    let args: Vec<String> = env::args().skip(1).collect();
    if let Ok(log) = env::var("WARLOCK_STUB_LOG")
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log)
    {
        let _ = writeln!(file, "{}\t{}", tool, args.join(" "));
    }
    if let Some(stdout) = scoped_var(&env_key, "STDOUT") {
        println!("{stdout}");
    } else if tool == "arcana" && matches!(args.first().map(String::as_str), Some("init" | "scan"))
    {
        println!(
            "{}",
            serde_json::json!({"schema":"arcana.analysis.v1","generation":"mock-generation","snapshot_id":"mock-id","outcome":"published","warnings":[]})
        );
    }
    if let Some(stderr) = scoped_var(&env_key, "STDERR") {
        eprintln!("{stderr}");
    }
    let code = scoped_var(&env_key, "EXIT")
        .and_then(|value| value.parse::<u8>().ok())
        .unwrap_or(0);
    ExitCode::from(code)
}
