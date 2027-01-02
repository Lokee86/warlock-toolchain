use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::progress::{ProgressIndicator, should_enable};
use crate::resolve::{ToolResolver, detect_pitlord_policy};

pub const STATUS_SCHEMA: &str = "warlock.status.v2";
pub const REVIEW_SCHEMA: &str = "warlock.review.v2";
pub const SYNC_SCHEMA: &str = "warlock.sync.v2";

#[derive(Debug, Clone)]
pub struct RepoFlags {
    pub repo: PathBuf,
    pub bundle: Option<PathBuf>,
    pub json: bool,
    pub extra: Vec<OsString>,
}

pub fn parse_repo_flags(args: &[OsString], allow_extra: bool) -> Result<RepoFlags, String> {
    let mut repo: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = None;
    let mut json_flag = false;
    let mut extra = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let current = args[index].to_string_lossy();
        match current.as_ref() {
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
    publish(resolver, flags, "init")
}

fn scribe_init(resolver: &ToolResolver, repo: &Path) -> Option<ProbeResult> {
    if !repo.join("docs").is_dir()
        || repo.join("archivist.toml").is_file()
        || repo.join("demon-docs.toml").is_file()
    {
        resolver
            .output
            .detail("skipping scribe init (no docs directory or configuration already exists)");
        return None;
    }
    if let Err(reason) = resolver.resolve("scribe") {
        resolver.output.verbose("skipping optional scribe");
        resolver
            .output
            .detail(format_args!("scribe resolve: {reason}"));
        return Some(ProbeResult {
            ok: true,
            exit_code: 0,
            output: json!({"skipped":true,"reason":reason}),
            stderr: String::new(),
        });
    }
    Some(probe_command(
        resolver,
        "scribe",
        &["init".into(), "--repo".into(), repo.as_os_str().to_owned()],
    ))
}

pub fn run_sync(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    let flags = match parse_repo_flags(args, false) {
        Ok(flags) => flags,
        Err(message) => return usage_error(&message),
    };
    publish(resolver, flags, "scan")
}

fn analysis_args(command: &str, repo: &Path) -> Vec<OsString> {
    let mut args = vec![command.into(), "--repo".into(), repo.as_os_str().to_owned()];
    if let Some(dir) = env::var_os("ARCANA_STATE_DIR").filter(|d| !d.is_empty()) {
        args.extend(["--state".into(), dir]);
    }
    args.push("--json".into());
    args
}

fn publish(resolver: &ToolResolver, flags: RepoFlags, command: &str) -> ExitCode {
    let effective = effective_resolver(resolver, flags.bundle);
    let label = format!("arcana {command}");
    let progress = ProgressIndicator::start(
        &label,
        effective.output.is_normal() && should_enable(flags.json),
    );
    let step = probe_step(
        &effective,
        "arcana",
        &analysis_args(command, &flags.repo),
        &progress,
        &label,
    );
    progress.finish();
    if !step.ok {
        return failure(&label, &step, flags.json);
    }
    if step.output["schema"] != "arcana.analysis.v1"
        || !step.output["generation"].is_string()
        || !step.output["snapshot_id"].is_string()
    {
        return failure(
            &label,
            &ProbeResult::from_error(
                "Expected an Arcana publication result. Check bundle versions.".into(),
            ),
            flags.json,
        );
    }
    let scribe = if command == "init" {
        scribe_init(&effective, &flags.repo)
    } else {
        None
    };
    let ok = scribe.as_ref().is_none_or(|s| s.ok);
    if flags.json {
        println!(
            "{}",
            json!({
                "schema":SYNC_SCHEMA, "ok":ok, "repo":flags.repo.display().to_string(),
                "analysis":step.output, "archivist":scribe.as_ref().map(ProbeResult::to_json),
                "failed_step":(!ok).then_some("scribe init")
            })
        );
    } else {
        println!(
            "Arcana {} for {} ({})",
            step.output["outcome"].as_str().unwrap_or("complete"),
            flags.repo.display(),
            step.output["generation"].as_str().unwrap_or_default()
        );
        if !step.stderr.is_empty() {
            eprintln!("{}", step.stderr);
        }
        if let Some(warnings) = step.output["warnings"].as_array() {
            for warning in warnings {
                eprintln!("{warning}");
            }
        }
        if let Some(scribe) = &scribe {
            if !scribe.ok {
                eprintln!("scribe init: {}", status_label(scribe));
            } else if let Some(reason) = scribe.output["reason"].as_str() {
                eprintln!("scribe init skipped: {reason}");
            }
        }
    }
    ExitCode::from(scribe.map_or(0, |s| s.exit_code.clamp(0, 255) as u8))
}

fn review_pin(
    repo: &Path,
    generation: Option<&str>,
) -> Result<Option<arcana::publication::Pin>, String> {
    let state = arcana::config::selected_state_root(repo, None)?;
    if generation.is_none()
        && !state
            .join("CURRENT")
            .try_exists()
            .map_err(|e| e.to_string())?
    {
        return Ok(None);
    }
    arcana::publication::pin_repository(repo, &state, generation)
        .map(Some)
        .map_err(|e| e.to_string())
}

fn check_docs(
    effective: &ToolResolver,
    repo: &Path,
    graph: Option<&Path>,
    progress: &ProgressIndicator,
) -> ProbeResult {
    let mut args = vec![
        "check".into(),
        "--repo".into(),
        repo.as_os_str().to_owned(),
        "--json".into(),
    ];
    if let Some(graph) = graph {
        args.extend(["--arcana".into(), graph.as_os_str().to_owned()]);
    }
    probe_step(effective, "scribe", &args, progress, "[2/2] scribe check")
}

pub fn run_status(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    let flags = match parse_repo_flags(args, false) {
        Ok(flags) => flags,
        Err(message) => return usage_error(&message),
    };
    let effective = effective_resolver(resolver, flags.bundle);
    let progress = ProgressIndicator::start(
        "[1/2] arcana status…",
        effective.output.is_normal() && should_enable(flags.json),
    );
    let arcana = probe_step(
        &effective,
        "arcana",
        &analysis_args("status", &flags.repo),
        &progress,
        "[1/2] arcana status",
    );
    let scribe = match arcana.output["generation"]
        .as_str()
        .map(|g| review_pin(&flags.repo, Some(g)))
        .transpose()
    {
        Ok(pin) => check_docs(
            &effective,
            &flags.repo,
            pin.flatten().as_ref().map(|p| p.graph.as_path()),
            &progress,
        ),
        Err(e) => ProbeResult::from_error(e),
    };
    let policy = detect_pitlord_policy(&flags.repo);
    progress.finish();
    let ok = arcana.ok && scribe.ok;
    if flags.json {
        let payload = json!({
            "schema": STATUS_SCHEMA,
            "ok": ok,
            "repo": flags.repo.display().to_string(),
            "pitlord_policy": policy.as_ref().map(|p| p.display().to_string()),
            "analysis": arcana.to_json(),
            "archivist": scribe.to_json(),
        });
        println!("{payload}");
    } else {
        println!("Warlock status: {}", flags.repo.display());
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
    let effective = effective_resolver(resolver, flags.bundle);
    let repo_arg = flags.repo.as_os_str().to_owned();
    let (explicit, extra) = match explicit_path(&flags.extra, "--policy") {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let (snapshot, extra) = match explicit_path(&extra, "--snapshot") {
        Ok(parsed) => parsed,
        Err(message) => return usage_error(&message),
    };
    let policy = explicit.or_else(|| detect_pitlord_policy(&flags.repo));
    match &policy {
        Some(path) => effective
            .output
            .verbose(format_args!("checking policy {}", path.display())),
        None => effective
            .output
            .verbose("no policy found, running the default architecture scan"),
    }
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
    let pin = match pin_review_graph(&flags.repo, snapshot.as_deref()) {
        Ok(pin) => pin,
        Err(message) => return runtime_error(&message),
    };
    let graph = pin
        .as_ref()
        .map(|p| p.graph.as_path())
        .or(snapshot.as_deref());
    if let Some(path) = graph {
        pitlord_args.extend(["--snapshot".into(), path.as_os_str().to_owned()]);
        if snapshot.is_none() {
            pitlord_args.push("--verify-current".into());
        }
    }
    pitlord_args.extend(extra);
    let progress = ProgressIndicator::start(
        "[1/2] pitlord…",
        effective.output.is_normal() && should_enable(flags.json),
    );
    let pitlord_label = if policy.is_some() {
        "[1/2] pitlord check"
    } else {
        "[1/2] pitlord scan"
    };
    let pitlord = probe_step(
        &effective,
        "pitlord",
        &pitlord_args,
        &progress,
        pitlord_label,
    );
    let scribe = check_docs(&effective, &flags.repo, graph, &progress);
    let ok = pitlord.ok && scribe.ok;
    progress.finish();
    if flags.json {
        let payload = json!({
            "schema": REVIEW_SCHEMA,
            "analysis":pin.as_ref().map(|p|json!({"generation":p.generation,"snapshot_id":p.snapshot_id,"warnings":p.warnings})),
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
    if pitlord.exit_code == 3 {
        return ExitCode::from(3);
    }
    ExitCode::from(u8::from(!ok))
}

fn pin_review_graph(
    repo: &Path,
    path: Option<&Path>,
) -> Result<Option<arcana::publication::Pin>, String> {
    let Some(path) = path else {
        return review_pin(repo, None);
    };
    let pin = arcana::publication::pin_graph_path(path).map_err(|e| e.to_string())?;
    if let Some(managed) = &pin {
        arcana::config::verify_repository(repo, managed.root()).map_err(|e| e.to_string())?;
    }
    Ok(pin)
}

fn record_path(flag: &str, slot: &mut Option<PathBuf>, candidate: PathBuf) -> Result<(), String> {
    match slot {
        Some(existing) if *existing != candidate => Err(format!(
            "conflicting `{flag}` values `{}` and `{}`",
            existing.display(),
            candidate.display()
        )),
        Some(_) => Ok(()),
        None => {
            *slot = Some(candidate);
            Ok(())
        }
    }
}

fn explicit_path(
    extra: &[OsString],
    flag: &str,
) -> Result<(Option<PathBuf>, Vec<OsString>), String> {
    let mut selected: Option<PathBuf> = None;
    let prefix = format!("{flag}=");
    let mut rest = Vec::with_capacity(extra.len());
    let mut index = 0;
    while index < extra.len() {
        let argument = &extra[index];
        let text = argument.to_string_lossy();
        if text == flag {
            let value = extra
                .get(index + 1)
                .filter(|value| !value.to_string_lossy().starts_with('-'))
                .ok_or_else(|| format!("missing value for `{flag}`"))?;
            record_path(flag, &mut selected, PathBuf::from(value))?;
            index += 1;
        } else if let Some(value) = text.strip_prefix(&prefix) {
            if value.is_empty() {
                return Err(format!("missing value for `{flag}`"));
            }
            record_path(flag, &mut selected, PathBuf::from(value))?;
        } else {
            rest.push(argument.clone());
        }
        index += 1;
    }
    Ok((selected, rest))
}

pub fn run_ui(resolver: &ToolResolver, args: &[OsString]) -> ExitCode {
    let flags = match parse_repo_flags(args, true) {
        Ok(flags) => flags,
        Err(message) => return usage_error(&message),
    };
    let mut forwarded = args.to_vec();
    if flags.bundle.is_none()
        && let Some(bundle) = &resolver.bundle
    {
        // The GUI resolves its own children. An explicit leading --bundle
        // must win over an inherited WARLOCK_BUNDLE there too.
        forwarded.push(OsString::from("--bundle"));
        forwarded.push(bundle.as_os_str().to_owned());
    }
    let effective = effective_resolver(resolver, flags.bundle);
    match effective.resolve("warlock-ui") {
        Ok(_) => run_passthrough(&effective, "warlock-ui", &forwarded),
        Err(_) => {
            eprintln!(
                "warlock ui: optional `warlock-ui` component is not installed.\nThe native GUI is optional. All CLI and MCP commands work without it."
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
    if !has_flag(&forwarded, "--repo") {
        let cwd = match env::current_dir() {
            Ok(path) => path,
            Err(err) => {
                return Some(Err(format!("failed to read current directory: {err}")));
            }
        };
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

impl ProbeResult {
    fn from_output(output: std::process::Output) -> Self {
        let stdout = stdout_text(&output);
        let parsed = serde_json::from_str::<Value>(&stdout).unwrap_or(Value::String(stdout));
        Self {
            ok: output.status.success(),
            exit_code: output.status.code().unwrap_or(1),
            output: parsed,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        }
    }

    fn from_error(message: String) -> Self {
        Self {
            ok: false,
            exit_code: 127,
            output: Value::Null,
            stderr: message,
        }
    }
}

fn probe_step(
    resolver: &ToolResolver,
    tool: &'static str,
    args: &[OsString],
    progress: &ProgressIndicator,
    label: &str,
) -> ProbeResult {
    progress.set_message(format!("{label}…"));
    let step = std::time::Instant::now();
    let probe = probe_command(resolver, tool, args);
    progress.finish_step(label, probe.ok, step.elapsed());
    probe
}

fn probe_command(resolver: &ToolResolver, tool: &'static str, args: &[OsString]) -> ProbeResult {
    resolver
        .run_capture(tool, args)
        .map_or_else(ProbeResult::from_error, ProbeResult::from_output)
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

fn failure(step: &str, failed: &ProbeResult, as_json: bool) -> ExitCode {
    let stderr = &failed.stderr;
    let stdout = &failed.output;
    let code = failed.exit_code;
    if as_json {
        let committed = stdout["schema"] == "arcana.analysis.v1";
        let payload = json!({
            "schema": SYNC_SCHEMA,
            "ok": false,
            "analysis": committed.then_some(stdout),
            "failed_step": step,
            "exit_code": code,
            "stdout": (!committed).then_some(stdout),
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
        Some(path) => ToolResolver {
            bundle: Some(path),
            output: base.output.clone(),
        },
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

/// Mirror `run_review`'s policy detection before global flags are stripped so
/// `prepare` treats `--ratchet` as a literal value only in scan mode.
pub fn review_is_check_mode(args: &[OsString]) -> bool {
    let Ok(flags) = parse_repo_flags(args, true) else {
        return false;
    };
    let explicit = explicit_path(&flags.extra, "--policy")
        .map(|(path, _)| path)
        .unwrap_or_default();
    explicit.is_some() || detect_pitlord_policy(&flags.repo).is_some()
}

pub fn usage_error(message: &str) -> ExitCode {
    eprintln!("warlock: {message}");
    ExitCode::from(2)
}

pub fn diagnostic_usage_error(message: &str) -> ExitCode {
    let diagnostic = json!({
        "schema": "warlock.diagnostic.v1",
        "tool": "warlock",
        "code": "WARLOCK_USAGE_ERROR",
        "exit_class": "usage_error",
        "exit_code": 2,
        "message": message,
    });
    eprintln!("{diagnostic}");
    ExitCode::from(2)
}

pub fn runtime_error(message: &str) -> ExitCode {
    eprintln!("warlock: {message}");
    ExitCode::from(1)
}
