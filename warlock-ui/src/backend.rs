use std::env;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};

use crate::model::{
    AdrDocument, ImpactResult, SourceFile, WorkspaceSnapshot, parse_archivist_diagnostics,
    parse_doctor_binaries, parse_graph_export, parse_impact, parse_pitlord_findings,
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

const SOURCE_PREVIEW_LINES: u64 = 400;
const ADR_MAX_BYTES: usize = 32 * 1024;

/// Read a bounded, line-numbered slice of `repo/<rel_path>` for the Explore
/// pane. Path traversal is rejected fail-closed; when `focus_line` is given
/// for a large file, the window is centered on it.
pub fn read_source_preview(
    repo: &std::path::Path,
    rel_path: &str,
    focus_line: Option<u64>,
) -> Result<SourceFile, String> {
    let rel = std::path::Path::new(rel_path);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!(
            "refusing to read `{rel_path}` outside the repository"
        ));
    }
    let full = repo.join(rel);
    let canonical =
        std::fs::canonicalize(&full).map_err(|e| format!("cannot read `{rel_path}`: {e}"))?;
    if let Ok(repo_root) = std::fs::canonicalize(repo)
        && !canonical.starts_with(&repo_root)
    {
        return Err(format!(
            "refusing to read `{rel_path}` outside the repository"
        ));
    }
    let text = std::fs::read_to_string(&canonical)
        .map_err(|e| format!("cannot read `{rel_path}`: {e}"))?;
    let all: Vec<&str> = text.lines().collect();
    let total = all.len();
    let start = match focus_line {
        Some(line) if total as u64 > SOURCE_PREVIEW_LINES => line
            .saturating_sub(SOURCE_PREVIEW_LINES / 2)
            .min(total as u64 - SOURCE_PREVIEW_LINES),
        _ => 0,
    };
    let lines: Vec<String> = all
        .iter()
        .skip(start as usize)
        .take(SOURCE_PREVIEW_LINES as usize)
        .map(|l| (*l).to_owned())
        .collect();
    Ok(SourceFile {
        path: rel_path.to_owned(),
        start_line: start + 1,
        lines,
        focus_line,
        total_lines: total,
    })
}

/// Discover architecture decision records under `docs/decisions/` (or
/// `docs/adr/`), each bounded to 32 KB.
pub fn load_adrs(repo: &std::path::Path) -> Vec<AdrDocument> {
    let mut docs = Vec::new();
    for dir in [repo.join("docs/decisions"), repo.join("docs/adr")] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "md"))
            .collect();
        paths.sort();
        for path in paths {
            if let Some(doc) = read_adr(&path) {
                docs.push(doc);
            }
        }
        if !docs.is_empty() {
            break;
        }
    }
    docs
}

fn read_adr(path: &std::path::Path) -> Option<AdrDocument> {
    let filename = path.file_name()?.to_string_lossy().into_owned();
    let bytes = std::fs::read(path).ok()?;
    let truncated = &bytes[..bytes.len().min(ADR_MAX_BYTES)];
    let content = String::from_utf8_lossy(truncated).into_owned();
    let title = content
        .lines()
        .find_map(|line| line.strip_prefix("# ").map(str::trim))
        .filter(|t| !t.is_empty())
        .unwrap_or(&filename)
        .to_owned();
    Some(AdrDocument {
        title,
        filename,
        content,
    })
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

    #[test]
    fn read_source_preview_reads_lines_and_rejects_traversal() {
        let root = unique_dir("source");
        let sub = root.join("src");
        fs::create_dir_all(&sub).unwrap();
        let content: String = (1..=500).map(|i| format!("line {i}\n")).collect();
        fs::write(sub.join("main.rs"), &content).unwrap();

        let first = read_source_preview(&root, "src/main.rs", None).unwrap();
        assert_eq!(first.start_line, 1);
        assert_eq!(first.lines.len(), 400);
        assert_eq!(first.total_lines, 500);

        let focused = read_source_preview(&root, "src/main.rs", Some(420)).unwrap();
        assert!(focused.start_line > 1, "focused window centers on line");
        assert_eq!(focused.lines.len(), 400);

        let traversal = read_source_preview(&root, "../outside.rs", None);
        assert!(traversal.is_err(), "traversal must be rejected");
        let nested = read_source_preview(&root, "src/../../outside.rs", None);
        assert!(nested.is_err(), "nested traversal must be rejected");

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn load_adrs_reads_decisions_dir() {
        let root = unique_dir("adrs");
        let dir = root.join("docs/decisions");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("0001-use-iced.md"),
            "# Use iced for the GUI\n\nBody.",
        )
        .unwrap();
        fs::write(dir.join("0002-skip.md"), "no heading").unwrap();
        fs::write(dir.join("ignored.txt"), "# not markdown").unwrap();

        let adrs = load_adrs(&root);
        assert_eq!(adrs.len(), 2);
        assert_eq!(adrs[0].title, "Use iced for the GUI");
        assert_eq!(adrs[1].title, "0002-skip.md");

        fs::remove_dir_all(&root).ok();
    }
}
