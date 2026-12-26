use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::resolve::{ToolResolver, detect_pitlord_policy};

pub const STATUS_SCHEMA: &str = "warlock.status.v1";
pub const REVIEW_SCHEMA: &str = "warlock.review.v1";
pub const SYNC_SCHEMA: &str = "warlock.sync.v1";

#[derive(Debug, Clone)]
pub struct RepoFlags {
    pub repo: PathBuf,
    pub bundle: Option<PathBuf>,
    pub json: bool,
    pub help: bool,
    pub extra: Vec<OsString>,
}

pub fn parse_repo_flags(args: &[OsString], allow_extra: bool) -> Result<RepoFlags, String> {
    let mut repo: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = None;
    let mut json_flag = false;
    let mut help = false;
    let mut extra = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let current = args[index].to_string_lossy();
        match current.as_ref() {
            "-h" | "--help" => help = true,
            "--json" => json_flag = true,
            "--repo" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "missing value for `--repo`".to_owned())?;
                repo = Some(PathBuf::from(value));
            }
            "--bundle" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "missing value for `--bundle`".to_owned())?;
                bundle = Some(PathBuf::from(value));
            }
            _ if allow_extra => extra.push(args[index].clone()),
            other => return Err(format!("unexpected argument `{other}`")),
        }
        index += 1;
    }
    let repo = match repo {
        Some(path) => path,
        None => {
            env::current_dir().map_err(|err| format!("failed to read current directory: {err}"))?
        }
    };
    Ok(RepoFlags {
        repo,
        bundle,
        json: json_flag,
        help,
        extra,
    })
}

pub fn run_doctor(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    let mut forwarded = Vec::with_capacity(args.len() + 3);
    forwarded.push(OsString::from("doctor"));
    if let Some(bundle) = &resolver.bundle
        && !has_flag(args, "--bundle")
    {
        forwarded.push(OsString::from("--bundle"));
        forwarded.push(bundle.as_os_str().to_owned());
    }
    forwarded.extend_from_slice(args);
    run_passthrough(resolver, "warlock-mcp", &forwarded)
}

pub fn run_init(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Usage: warlock init [--repo <path>] [--bundle <path>] [--json]\n       warlock init --mcp <client> [--repo <path>] [--data-dir <path>] [--write <path>] [--force] [--json]"
        );
        return ExitCode::SUCCESS;
    }
    if let Some(mcp_args) = extract_mcp_init_args(args) {
        return match mcp_args {
            Ok(forwarded) => run_passthrough(resolver, "warlock-mcp", &forwarded),
            Err(message) => usage_error(&message),
        };
    }
    let flags = match parse_repo_flags(args, false) {
        Ok(flags) => flags,
        Err(message) => return usage_error(&message),
    };
    let effective = effective_resolver(resolver, flags.bundle.clone());
    let repo_str = flags.repo.as_os_str().to_owned();
    let init_args = [
        OsString::from("init"),
        OsString::from("--repo"),
        repo_str.clone(),
    ];
    let init_out = match effective.run_capture("lexicon", &init_args) {
        Ok(out) => out,
        Err(message) => return runtime_error(&message),
    };
    if !init_out.status.success() {
        return report_step_failure("lexicon init", &init_out, flags.json);
    }
    run_sync_steps(&effective, &flags.repo, flags.json)
}

pub fn run_sync(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    let flags = match parse_repo_flags(args, false) {
        Ok(flags) => flags,
        Err(message) => return usage_error(&message),
    };
    if flags.help {
        println!("Usage: warlock sync [--repo <path>] [--bundle <path>] [--json]");
        return ExitCode::SUCCESS;
    }
    let effective = effective_resolver(resolver, flags.bundle);
    run_sync_steps(&effective, &flags.repo, flags.json)
}

fn run_sync_steps(resolver: &ToolResolver, repo: &Path, as_json: bool) -> ExitCode {
    let repo_arg = repo.as_os_str().to_owned();
    let scan_args = [
        OsString::from("scan"),
        OsString::from("--repo"),
        repo_arg.clone(),
    ];
    let scan_out = match resolver.run_capture("lexicon", &scan_args) {
        Ok(out) => out,
        Err(message) => return runtime_error(&message),
    };
    if !scan_out.status.success() {
        return report_step_failure("lexicon scan", &scan_out, as_json);
    }
    let sync_args = [OsString::from("sync"), OsString::from("--repo"), repo_arg];
    let sync_out = match resolver.run_capture("arcana", &sync_args) {
        Ok(out) => out,
        Err(message) => return runtime_error(&message),
    };
    if !sync_out.status.success() {
        return report_step_failure("arcana sync", &sync_out, as_json);
    }
    if as_json {
        let payload = json!({
            "schema": SYNC_SCHEMA,
            "ok": true,
            "repo": repo.display().to_string(),
            "lexicon_scan": stdout_text(&scan_out),
            "arcana_sync": stdout_text(&sync_out),
        });
        println!("{payload}");
    } else {
        println!("Synced Lexicon + Arcana for {}", repo.display());
    }
    ExitCode::SUCCESS
}

pub fn run_status(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    let flags = match parse_repo_flags(args, false) {
        Ok(flags) => flags,
        Err(message) => return usage_error(&message),
    };
    if flags.help {
        println!("Usage: warlock status [--repo <path>] [--bundle <path>] [--json]");
        return ExitCode::SUCCESS;
    }
    let effective = effective_resolver(resolver, flags.bundle);
    let repo_arg = flags.repo.as_os_str().to_owned();
    let lexicon = probe_command(
        &effective,
        "lexicon",
        &[
            OsString::from("status"),
            OsString::from("--repo"),
            repo_arg.clone(),
        ],
    );
    let arcana = probe_command(
        &effective,
        "arcana",
        &[
            OsString::from("status"),
            OsString::from("--repo"),
            repo_arg.clone(),
            OsString::from("--json"),
        ],
    );
    let scribe = probe_command(
        &effective,
        "scribe",
        &[
            OsString::from("check"),
            OsString::from("--repo"),
            repo_arg,
            OsString::from("--json"),
        ],
    );
    let policy = detect_pitlord_policy(&flags.repo);
    let ok = lexicon.ok && arcana.ok && scribe.ok;
    if flags.json {
        let payload = json!({
            "schema": STATUS_SCHEMA,
            "ok": ok,
            "repo": flags.repo.display().to_string(),
            "pitlord_policy": policy.as_ref().map(|p| p.display().to_string()),
            "lexicon": lexicon.to_json(),
            "arcana": arcana.to_json(),
            "archivist": scribe.to_json(),
        });
        println!("{payload}");
    } else {
        println!("Warlock status: {}", flags.repo.display());
        println!("  lexicon:   {}", status_label(&lexicon));
        println!("  arcana:    {}", status_label(&arcana));
        println!("  archivist: {}", status_label(&scribe));
        println!(
            "  pitlord:   {}",
            policy
                .as_ref()
                .map(|p| format!("policy at {}", p.display()))
                .unwrap_or_else(|| "no policy file detected".to_owned())
        );
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

pub fn run_review(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    let flags = match parse_repo_flags(args, true) {
        Ok(flags) => flags,
        Err(message) => return usage_error(&message),
    };
    if flags.help {
        println!(
            "Usage: warlock review [--repo <path>] [--bundle <path>] [--json] [pitlord args...]"
        );
        return ExitCode::SUCCESS;
    }
    let effective = effective_resolver(resolver, flags.bundle);
    let repo_arg = flags.repo.as_os_str().to_owned();
    let policy = detect_pitlord_policy(&flags.repo);
    let mut pitlord_args = match &policy {
        Some(path) => vec![
            OsString::from("check"),
            OsString::from("--repo"),
            repo_arg.clone(),
            OsString::from("--policy"),
            path.as_os_str().to_owned(),
            OsString::from("--json"),
        ],
        None => vec![
            OsString::from("scan"),
            OsString::from("--repo"),
            repo_arg.clone(),
            OsString::from("--json"),
        ],
    };
    pitlord_args.extend(flags.extra);
    let pitlord = probe_command(&effective, "pitlord", &pitlord_args);
    let scribe = probe_command(
        &effective,
        "scribe",
        &[
            OsString::from("check"),
            OsString::from("--repo"),
            repo_arg,
            OsString::from("--json"),
        ],
    );
    let ok = pitlord.ok && scribe.ok;
    if flags.json {
        let payload = json!({
            "schema": REVIEW_SCHEMA,
            "ok": ok,
            "repo": flags.repo.display().to_string(),
            "pitlord_mode": if policy.is_some() { "check" } else { "scan" },
            "pitlord": pitlord.to_json(),
            "archivist": scribe.to_json(),
        });
        println!("{payload}");
    } else {
        println!("Warlock review: {}", flags.repo.display());
        println!("  pitlord:   {}", status_label(&pitlord));
        println!("  archivist: {}", status_label(&scribe));
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

pub fn run_ui(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Usage: warlock ui [--repo <path>] [--port <n>]\nLaunches the optional `warlock-ui` local Web UI when installed."
        );
        return ExitCode::SUCCESS;
    }
    match resolver.resolve("warlock-ui") {
        Ok(_) => run_passthrough(resolver, "warlock-ui", args),
        Err(_) => {
            eprintln!(
                "warlock ui: optional `warlock-ui` component is not installed.\nThe local Web UI is an optional v1.0.0 component; all CLI and MCP commands work without it."
            );
            ExitCode::from(1)
        }
    }
}

pub fn run_shortcut(
    resolver: &ToolResolver,
    tool: &'static str,
    subcommand: &'static str,
    args: &[OsString],
) -> ExitCode {
    let mut forwarded = Vec::with_capacity(args.len() + 1);
    forwarded.push(OsString::from(subcommand));
    forwarded.extend_from_slice(args);
    run_passthrough(resolver, tool, &forwarded)
}

pub fn run_passthrough(resolver: &ToolResolver, tool: &'static str, args: &[OsString]) -> ExitCode {
    match resolver.run_inherit(tool, args) {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(message) => runtime_error(&message),
    }
}

fn extract_mcp_init_args(args: &[OsString]) -> Option<Result<Vec<OsString>, String>> {
    let pos = args.iter().position(|a| a == "--mcp")?;
    let client = match args.get(pos + 1) {
        Some(value) if !value.to_string_lossy().starts_with('-') => value.clone(),
        _ => return Some(Err("missing client name after `--mcp`".to_owned())),
    };
    let mut forwarded = vec![OsString::from("init"), OsString::from("--client"), client];
    for (index, arg) in args.iter().enumerate() {
        if index != pos && index != pos + 1 {
            forwarded.push(arg.clone());
        }
    }
    if !has_flag(&forwarded, "--repo")
        && let Ok(cwd) = env::current_dir()
    {
        forwarded.push(OsString::from("--repo"));
        forwarded.push(cwd.into_os_string());
    }
    Some(Ok(forwarded))
}

struct ProbeResult {
    ok: bool,
    exit_code: i32,
    output: Value,
    stderr: String,
}

impl ProbeResult {
    fn to_json(&self) -> Value {
        json!({
            "ok": self.ok,
            "exit_code": self.exit_code,
            "output": self.output,
            "stderr": self.stderr,
        })
    }
}

fn probe_command(resolver: &ToolResolver, tool: &'static str, args: &[OsString]) -> ProbeResult {
    match resolver.run_capture(tool, args) {
        Ok(output) => {
            let stdout = stdout_text(&output);
            let parsed = serde_json::from_str::<Value>(&stdout).unwrap_or(Value::String(stdout));
            ProbeResult {
                ok: output.status.success(),
                exit_code: output.status.code().unwrap_or(1),
                output: parsed,
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            }
        }
        Err(message) => ProbeResult {
            ok: false,
            exit_code: 127,
            output: Value::Null,
            stderr: message,
        },
    }
}

fn status_label(probe: &ProbeResult) -> String {
    if probe.ok {
        "ok".to_owned()
    } else if !probe.stderr.is_empty() {
        format!("error ({})", first_line(&probe.stderr))
    } else {
        format!("failed (exit {})", probe.exit_code)
    }
}

fn report_step_failure(step: &str, output: &std::process::Output, as_json: bool) -> ExitCode {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let stdout = stdout_text(output);
    let code = output.status.code().unwrap_or(1);
    if as_json {
        let payload = json!({
            "schema": SYNC_SCHEMA,
            "ok": false,
            "failed_step": step,
            "exit_code": code,
            "stdout": stdout,
            "stderr": stderr,
        });
        println!("{payload}");
    } else {
        eprintln!("warlock: `{step}` failed (exit {code})");
        if !stderr.is_empty() {
            eprintln!("{stderr}");
        }
    }
    ExitCode::from(code.clamp(1, 255) as u8)
}

fn effective_resolver(base: &ToolResolver, override_bundle: Option<PathBuf>) -> ToolResolver {
    match override_bundle {
        Some(path) => ToolResolver { bundle: Some(path) },
        None => base.clone(),
    }
}

fn has_flag(args: &[OsString], flag: &str) -> bool {
    args.iter().any(|arg| arg == flag)
}

fn stdout_text(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or(text)
}

pub fn usage_error(message: &str) -> ExitCode {
    eprintln!("warlock: {message}");
    ExitCode::from(2)
}

pub fn runtime_error(message: &str) -> ExitCode {
    eprintln!("warlock: {message}");
    ExitCode::from(1)
}
