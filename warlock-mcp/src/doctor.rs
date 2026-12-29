//! `warlock-mcp doctor` — toolchain and repository-state health check.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::{Value, json};
use warlock_cli_support::Output;

const REQUIRED_TOOLS: &[&str] = &["lexicon", "arcana", "pitlord", "scribe", "warlock-mcp"];
/// Source-build extras outside the released five-program bundle. Absence is
/// not a failure; a present copy must still match the expected version.
const OPTIONAL_TOOLS: &[&str] = &["warlock"];
const RUNTIMES: &[(&str, &str, &[&str])] = &[
    ("go", "version", &["go"]),
    ("dotnet", "--version", &["csharp"]),
    ("node", "--version", &["typescript", "javascript", "svelte"]),
];

const USAGE: &str =
    "Usage: warlock-mcp doctor [--repo <path>] [--bundle <path>] [--json] [--help|-h]";

struct DoctorArgs {
    repo: Option<PathBuf>,
    bundle: Option<PathBuf>,
    json: bool,
}

fn parse_args(
    args: impl Iterator<Item = OsString>,
    valued: &[&str],
    switches: &[&str],
) -> Result<(BTreeMap<String, OsString>, BTreeSet<String>), String> {
    let mut values = BTreeMap::new();
    let mut flags = BTreeSet::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        let flag = arg
            .into_string()
            .map_err(|_| "Invalid option name.".to_owned())?;
        if valued.contains(&flag.as_str()) {
            let value = args
                .next()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("Missing value for {flag}"))?;
            if values.insert(flag.clone(), value).is_some() {
                return Err(format!("Duplicate option {flag}"));
            }
        } else if switches.contains(&flag.as_str()) {
            flags.insert(flag);
        } else {
            return Err(format!("Unknown option {flag}"));
        }
    }
    Ok((values, flags))
}

fn parse(args: impl Iterator<Item = OsString>) -> Result<DoctorArgs, ExitCode> {
    let (values, flags) = match parse_args(args, &["--repo", "--bundle"], &["--json"]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("warlock-mcp doctor: {error}\n{USAGE}");
            return Err(ExitCode::from(2));
        }
    };
    Ok(DoctorArgs {
        repo: values.get("--repo").map(PathBuf::from),
        bundle: values.get("--bundle").map(PathBuf::from),
        json: flags.contains("--json"),
    })
}

fn exe_name(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_owned()
    }
}

fn path_lookup(tool: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").into_iter().find_map(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(exe_name(tool)))
            .find(|candidate| candidate.is_file())
    })
}

fn bundle_bin(bundle: &Path) -> PathBuf {
    if bundle.join("bin").is_dir() {
        bundle.join("bin")
    } else {
        bundle.to_path_buf()
    }
}

/// Resolution order: `--bundle/{bin/,}<tool>`, then the current executable's
/// sibling, then `PATH`.
fn tool_path(tool: &str, bundle: Option<&Path>) -> Option<PathBuf> {
    if let Some(bundle) = bundle {
        let candidate = bundle_bin(bundle).join(exe_name(tool));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Ok(current) = std::env::current_exe()
        && let Some(dir) = current.parent()
    {
        let candidate = dir.join(exe_name(tool));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    path_lookup(tool)
}

/// Extract the first semantic-version token (digits, dots, and an optional
/// `-<alnum/dot/dash>` prerelease suffix) from output.
fn parse_version(output: &str) -> Option<String> {
    output.split_whitespace().find_map(|token| {
        let token = token
            .trim_start_matches(|ch: char| !ch.is_ascii_digit())
            .trim_end_matches(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '.' | '-'));
        let (core, prerelease) = token
            .split_once('-')
            .map_or((token, None), |(core, rest)| (core, Some(rest)));
        let core_ok = core.contains('.')
            && core
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
        let pre_ok = prerelease.is_none_or(|pre| {
            !pre.is_empty()
                && pre
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        });
        (core_ok && pre_ok).then(|| token.to_owned())
    })
}

fn probe_version(path: &Path, arg: &str) -> Option<String> {
    let output = Command::new(path)
        .arg(arg)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| parse_version(&String::from_utf8_lossy(&output.stdout)))?
}

fn binary_report(tool: &str, bundle: Option<&Path>, expected: &str, required: bool) -> Value {
    if tool == "warlock-mcp" && bundle.is_none() {
        let path = std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        return json!({
            "name": tool, "required": required, "found": true, "path": path,
            "version": expected, "matches_expected": true,
        });
    }
    let path = match bundle {
        // `--bundle` validates the bundled warlock-mcp itself; no fallback.
        Some(bundle) if tool == "warlock-mcp" => {
            let candidate = bundle_bin(bundle).join(exe_name(tool));
            candidate.is_file().then_some(candidate)
        }
        _ => tool_path(tool, bundle),
    };
    // `lexicon` exposes `version` rather than `--version`; probe both.
    let version = path
        .as_deref()
        .and_then(|path| probe_version(path, "--version"))
        .or_else(|| {
            path.as_deref()
                .and_then(|path| probe_version(path, "version"))
        });
    json!({
        "name": tool,
        "required": required,
        "found": path.is_some(),
        "path": path.map(|path| path.display().to_string()),
        "version": version,
        "matches_expected": version.as_deref() == Some(expected),
    })
}

fn runtime_report(name: &str, arg: &str, adapters: &[&str]) -> Value {
    let path = path_lookup(name);
    let version = path.as_deref().and_then(|path| probe_version(path, arg));
    let available = version.is_some();
    json!({
        "name": name,
        "available": available,
        "version": version,
        "adapters": adapters,
        "hint": if available {
            Value::Null
        } else {
            json!(format!(
                "{name} runtime not found on PATH; {adapters} adapter analysis degrades gracefully",
                adapters = adapters.join("/")
            ))
        },
    })
}

fn initialized_lexicon(warlock: &Path) -> bool {
    let lexicon = warlock.join("lexicon");
    lexicon.join("current").exists()
        || lexicon.join("snapshots").is_dir()
        || lexicon.join("config.json").is_file()
}

fn initialized_arcana(warlock: &Path) -> bool {
    warlock
        .join("arcana")
        .read_dir()
        .is_ok_and(|mut entries| entries.next().is_some())
}

fn next_steps(repo: &Path, report: &Value) -> Vec<String> {
    let mut steps = Vec::new();
    let path = repo.display();
    if !report["lexicon_initialized"].as_bool().unwrap_or(false) {
        steps.push(format!("lexicon init --repo \"{path}\""));
    }
    if !report["arcana_initialized"].as_bool().unwrap_or(false) {
        steps.push(format!("arcana sync --repo \"{path}\""));
    }
    steps
}

fn pitlord_policy_present(repo: &Path, warlock: &Path) -> bool {
    [
        repo.join("tools/pitlord/policy.json"),
        warlock.join("pitlord/policy.json"),
        repo.join("pitlord.json"),
        warlock.join("pitlord.toml"),
        repo.join("pitlord.toml"),
        repo.join(".pitlord.toml"),
        warlock.join("pitlord"),
    ]
    .iter()
    .any(|path| path.exists())
}

fn repo_report(repo: &Path) -> Value {
    let warlock = repo.join(".warlock");
    let mut report = json!({
        "path": repo.display().to_string(),
        "exists": repo.is_dir(),
        "lexicon_initialized": initialized_lexicon(&warlock),
        "arcana_initialized": initialized_arcana(&warlock),
        "pitlord_policy_present": pitlord_policy_present(repo, &warlock),
    });
    report["next_steps"] = json!(next_steps(repo, &report));
    report
}

fn line(status: &str, name: &str, detail: &str) -> String {
    format!("  {name:<12} {status:<9} {detail}")
}

fn text_binaries(binaries: &[Value]) -> Vec<String> {
    binaries
        .iter()
        .map(|binary| {
            let status = if binary["found"].as_bool().unwrap_or(false)
                && binary["matches_expected"].as_bool().unwrap_or(false)
            {
                "ok"
            } else if binary["found"].as_bool().unwrap_or(false) {
                "mismatch"
            } else if binary["required"].as_bool().unwrap_or(true) {
                "missing"
            } else {
                "absent"
            };
            let version = binary["version"].as_str().unwrap_or("-");
            let path = binary["path"].as_str().unwrap_or("-");
            line(
                status,
                binary["name"].as_str().unwrap_or("?"),
                &format!("{version}  {path}"),
            )
        })
        .collect()
}

fn text_runtimes(runtimes: &[Value]) -> Vec<String> {
    runtimes
        .iter()
        .map(|runtime| {
            let status = if runtime["available"].as_bool().unwrap_or(false) {
                "ok"
            } else {
                "missing"
            };
            let detail = runtime["version"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| runtime["hint"].as_str().map(str::to_owned))
                .unwrap_or_default();
            line(status, runtime["name"].as_str().unwrap_or("?"), &detail)
        })
        .collect()
}

fn print_text(report: &Value) {
    println!(
        "Warlock doctor (expected version {})",
        report["expected_version"].as_str().unwrap_or("?")
    );
    println!("\nBinaries:");
    for row in text_binaries(
        report["binaries"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    ) {
        println!("{row}");
    }
    println!("\nOptional runtimes:");
    for row in text_runtimes(
        report["runtimes"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    ) {
        println!("{row}");
    }
    if let Some(repo) = report["repo"].as_object() {
        println!("\nRepository state:");
        for key in [
            "path",
            "exists",
            "lexicon_initialized",
            "arcana_initialized",
            "pitlord_policy_present",
        ] {
            let value = &repo[key];
            let rendered = match value {
                Value::Bool(value) => value.to_string(),
                _ => value.as_str().unwrap_or("null").to_owned(),
            };
            println!("  {key:<22} {rendered}");
        }
        for step in repo["next_steps"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!("  next: {step}", step = step.as_str().unwrap_or("?"));
        }
    }
    println!("\nok: {}", report["ok"].as_bool().unwrap_or(false));
}

pub fn run(args: impl Iterator<Item = OsString>, version: &str, output: Output) -> ExitCode {
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    output.verbose(format_args!("Checking tool versions against {version}"));
    output.detail(format_args!(
        "Bundle supplied={}, repository check requested={}",
        parsed.bundle.is_some(),
        parsed.repo.is_some()
    ));
    let progress = crate::progress::ProgressIndicator::start(
        "warlock-mcp: running diagnostics…",
        output.is_normal() && crate::progress::should_enable(parsed.json),
    );
    let binaries: Vec<Value> = REQUIRED_TOOLS
        .iter()
        .map(|tool| binary_report(tool, parsed.bundle.as_deref(), version, true))
        .chain(
            OPTIONAL_TOOLS
                .iter()
                .map(|tool| binary_report(tool, parsed.bundle.as_deref(), version, false)),
        )
        .collect();
    output.verbose("Probing optional Go, .NET and Node runtimes");
    let runtimes: Vec<Value> = RUNTIMES
        .iter()
        .map(|(name, arg, adapters)| runtime_report(name, arg, adapters))
        .collect();
    let repo = parsed.repo.as_deref().map(repo_report);
    let binaries_ok = binaries.iter().all(|binary| {
        let found = binary["found"].as_bool().unwrap_or(false);
        let matches = binary["matches_expected"].as_bool().unwrap_or(false);
        let required = binary["required"].as_bool().unwrap_or(true);
        (found && matches) || (!found && !required)
    });
    let repo_ok = parsed.repo.as_deref().is_none_or(|repo| repo.is_dir());
    output.detail(format_args!(
        "Binary checks passed={binaries_ok}, repository valid={repo_ok}"
    ));
    let report = json!({
        "schema": "warlock.doctor.v1",
        "ok": binaries_ok && repo_ok,
        "expected_version": version,
        "binaries": binaries,
        "runtimes": runtimes,
        "repo": repo,
    });
    progress.finish();
    if parsed.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        print_text(&report);
    }
    if report["ok"].as_bool().unwrap_or(false) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::parse_version;

    #[test]
    fn parse_version_extracts_trailing_semver_tokens() {
        assert_eq!(parse_version("lexicon 0.6.0").as_deref(), Some("0.6.0"));
        assert_eq!(
            parse_version("go version go1.26.12 windows/amd64").as_deref(),
            Some("1.26.12")
        );
        assert_eq!(parse_version("v24.22.3").as_deref(), Some("24.22.3"));
        assert_eq!(parse_version("8.0.428").as_deref(), Some("8.0.428"));
        assert_eq!(
            parse_version("warlock-mcp 0.9.0-rc1").as_deref(),
            Some("0.9.0-rc1")
        );
        assert_eq!(
            parse_version("warlock-mcp 0.9.0-rc.1").as_deref(),
            Some("0.9.0-rc.1")
        );
        assert_eq!(parse_version("no version here"), None);
        assert_eq!(parse_version("arcana beta"), None);
    }
}
