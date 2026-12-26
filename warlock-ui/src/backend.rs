use std::env;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};

use crate::model::{
    ImpactResult, WorkspaceSnapshot, parse_archivist_diagnostics, parse_doctor_binaries,
    parse_graph_export, parse_impact, parse_pitlord_findings,
};

#[derive(Debug, Clone)]
pub struct BackendConfig {
    pub repo: PathBuf,
    pub bundle: Option<PathBuf>,
}

/// Last-modified time of the synced Arcana (or Lexicon) snapshot marker, used
/// by live auto-reload to detect external `arcana sync` runs.
pub fn snapshot_mtime(repo: &std::path::Path) -> Option<std::time::SystemTime> {
    for candidate in [
        repo.join(".warlock/arcana/CURRENT"),
        repo.join(".warlock/lexicon/CURRENT"),
    ] {
        if let Ok(meta) = std::fs::metadata(&candidate)
            && let Ok(mtime) = meta.modified()
        {
            return Some(mtime);
        }
    }
    None
}

impl BackendConfig {
    pub fn resolve_tool(&self, name: &str) -> Result<PathBuf, String> {
        let file = executable_name(name);
        if let Some(bundle) = &self.bundle {
            for candidate in [bundle.join("bin").join(&file), bundle.join(&file)] {
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
            return Err(format!(
                "missing bundled `{name}` under `{}`",
                bundle.display()
            ));
        }
        if let Ok(current) = env::current_exe()
            && let Some(dir) = current.parent()
        {
            let sibling = dir.join(&file);
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
        if let Some(found) = find_on_path(&file) {
            return Ok(found);
        }
        Err(format!(
            "`{name}` not found alongside `warlock-ui` or on PATH"
        ))
    }
}

pub fn load_workspace(config: &BackendConfig) -> WorkspaceSnapshot {
    let mut snapshot = WorkspaceSnapshot::default();
    let repo_arg = config.repo.to_string_lossy().into_owned();

    // 1. Arcana status (current snapshot directory + lexicon snapshot id)
    match run_json(config, "arcana", &["status", "--repo", &repo_arg, "--json"]) {
        Ok(value) => {
            snapshot.snapshot_id = value
                .get("lexicon_snapshot_id")
                .or_else(|| value.get("snapshot_id"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            snapshot.snapshot_dir = value
                .get("snapshot")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        Err(err) => snapshot.warnings.push(format!("Arcana status: {err}")),
    }

    // 2. Arcana protocol export_graph
    if let Some(snapshot_dir) = snapshot.snapshot_dir.as_deref() {
        let export_req = format!("{}\n", json!({"op": "export_graph", "limit": 600}));
        match run_json_stdin(
            config,
            "arcana",
            &["protocol", "--snapshot", snapshot_dir],
            &export_req,
        ) {
            Ok(value) => snapshot.graph = parse_graph_export(&value),
            Err(err) => snapshot.warnings.push(format!("Arcana graph: {err}")),
        }
    }

    // 3. Pitlord scan findings
    match run_json(config, "pitlord", &["scan", "--repo", &repo_arg, "--json"]) {
        Ok(value) => snapshot.findings = parse_pitlord_findings(&value),
        Err(err) => snapshot.warnings.push(format!("Pitlord scan: {err}")),
    }

    // 4. Archivist docs check
    match run_json(config, "scribe", &["check", "--repo", &repo_arg, "--json"]) {
        Ok(value) => snapshot.docs = parse_archivist_diagnostics(&value),
        Err(err) => snapshot.warnings.push(format!("Archivist check: {err}")),
    }

    // 5. Doctor binary parity
    let mut doctor_args = vec!["doctor", "--repo", &repo_arg, "--json"];
    let bundle_owned = config
        .bundle
        .as_ref()
        .map(|b| b.to_string_lossy().into_owned());
    if let Some(bundle_str) = bundle_owned.as_deref() {
        doctor_args.push("--bundle");
        doctor_args.push(bundle_str);
    }
    if let Ok(value) = run_json(config, "warlock-mcp", &doctor_args) {
        snapshot.binaries = parse_doctor_binaries(&value);
    }

    snapshot
}

pub fn load_impact(
    config: &BackendConfig,
    snapshot_dir: Option<&str>,
    node_id: &str,
    numeric_id: Option<u64>,
) -> Result<ImpactResult, String> {
    let Some(snapshot_dir) = snapshot_dir else {
        return Err("no Arcana snapshot synced yet".to_owned());
    };
    let req = match numeric_id {
        Some(n) => format!(
            "{}\n",
            json!({"op": "impact", "node_id": n, "max_depth": 4})
        ),
        None => format!(
            "{}\n",
            json!({"op": "impact", "node_id": node_id, "max_depth": 4})
        ),
    };
    let value = run_json_stdin(
        config,
        "arcana",
        &["protocol", "--snapshot", snapshot_dir],
        &req,
    )?;
    Ok(parse_impact(node_id, &value))
}

pub fn run_sync(config: &BackendConfig) -> Result<WorkspaceSnapshot, String> {
    let repo_arg = config.repo.to_string_lossy().into_owned();
    run_checked(config, "lexicon", &["scan", "--repo", &repo_arg])?;
    run_checked(config, "arcana", &["sync", "--repo", &repo_arg])?;
    Ok(load_workspace(config))
}

fn run_checked(config: &BackendConfig, tool: &str, args: &[&str]) -> Result<(), String> {
    let bin = config.resolve_tool(tool)?;
    let output = Command::new(&bin)
        .args(args)
        .output()
        .map_err(|err| format!("failed to execute `{tool}`: {err}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if stderr.is_empty() {
        format!("`{tool}` exited with {}", output.status)
    } else {
        stderr
    })
}

fn run_json(config: &BackendConfig, tool: &str, args: &[&str]) -> Result<Value, String> {
    let bin = config.resolve_tool(tool)?;
    let output = Command::new(&bin)
        .args(args)
        .output()
        .map_err(|err| format!("failed to execute `{tool}`: {err}"))?;
    parse_stdout_json(tool, &output)
}

fn run_json_stdin(
    config: &BackendConfig,
    tool: &str,
    args: &[&str],
    stdin_payload: &str,
) -> Result<Value, String> {
    use std::io::Write;
    use std::process::Stdio;

    let bin = config.resolve_tool(tool)?;
    let mut child = Command::new(&bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("failed to launch `{tool}`: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_payload.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("failed waiting on `{tool}`: {err}"))?;
    parse_stdout_json(tool, &output)
}

fn parse_stdout_json(tool: &str, output: &std::process::Output) -> Result<Value, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Ok(value) = serde_json::from_str::<Value>(stdout.trim()) {
        return Ok(value);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(if stderr.is_empty() {
        format!("`{tool}` returned non-JSON output (exit {})", output.status)
    } else {
        stderr
    })
}

fn executable_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

fn find_on_path(file: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    env::split_paths(&path_var)
        .map(|dir| dir.join(file))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn unique_dir(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = env::temp_dir().join(format!("warlock-ui-{name}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_tool_prefers_bundle_bin_and_errors_when_missing() {
        let root = unique_dir("resolve");
        let bundle = root.join("bundle");
        let bin = bundle.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let file = executable_name("warlock-ui-fake-tool");
        fs::write(bin.join(&file), b"stub").unwrap();

        let config = BackendConfig {
            repo: root.clone(),
            bundle: Some(bundle.clone()),
        };
        let resolved = config
            .resolve_tool("warlock-ui-fake-tool")
            .expect("tool resolves from bundle bin");
        assert_eq!(resolved, bin.join(&file));

        // A tool absent from the bundle must not fall back to sibling/PATH.
        let missing = config
            .resolve_tool("warlock-ui-definitely-absent")
            .expect_err("absent tool must error");
        assert!(missing.contains("missing bundled"), "{missing}");
        assert!(
            missing.contains("warlock-ui-definitely-absent"),
            "{missing}"
        );

        fs::remove_dir_all(&root).ok();
    }
}
