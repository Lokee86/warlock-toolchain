use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use arcana::managed::config::selected_state_root;
use arcana::protocol::ProtocolSnapshot;
use arcana::publication::{Pin, pin_repository};
use serde_json::{Value, json};

use crate::model::{
    AdrDocument, ImpactResult, SourceFile, WorkspaceSnapshot, parse_archivist_diagnostics,
    parse_doctor_binaries, parse_graph_export, parse_impact, parse_pitlord_findings,
};

#[derive(Debug, Clone)]
pub struct BackendConfig {
    pub repo: PathBuf,
    pub bundle: Option<PathBuf>,
    pub output: warlock_cli_support::Output,
}

fn fresh_checkout(repo: &Path) -> bool {
    // A failed first scan can leave an empty store or a lock file behind.
    // Arcana owns recovery and rechecks the state under its writer lock.
    selected_state_root(repo, None).is_ok_and(|root| {
        ["config.json", "CURRENT"].into_iter().all(|name| {
            root.join(name)
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        })
    })
}

pub fn snapshot_mtime(repo: &Path) -> Option<std::time::SystemTime> {
    let metadata = selected_state_root(repo, None)
        .ok()?
        .join("CURRENT")
        .symlink_metadata()
        .ok()?;
    metadata
        .is_file()
        .then(|| metadata.modified().ok())
        .flatten()
}

fn arcana_args<'a>(repo: &'a str, action: &'a str) -> Vec<&'a str> {
    let mut args = vec![action, "--repo", repo];
    if action == "status" {
        args.push("--json");
    }
    args
}

fn selected_graph(repo: &Path, status: &Value) -> Result<Option<Pin>, String> {
    let Some(generation) = status["generation"].as_str() else {
        return if status["snapshot"].is_null() && status["snapshot_id"].is_null() {
            Ok(None)
        } else {
            Err("Arcana returned an incomplete publication.".into())
        };
    };
    let state = selected_state_root(repo, None)?;
    let pin = pin_repository(repo, &state, Some(generation)).map_err(|e| e.to_string())?;
    let reported = status["snapshot"]
        .as_str()
        .ok_or("Arcana did not return a graph directory.")?;
    if status["snapshot_id"] != pin.snapshot_id
        || pin.graph.canonicalize().map_err(|e| e.to_string())?
            != Path::new(reported)
                .canonicalize()
                .map_err(|e| e.to_string())?
    {
        return Err("Arcana status does not match the selected generation.".into());
    }
    Ok(Some(pin))
}

impl BackendConfig {
    pub fn resolve_tool(&self, name: &str) -> Result<PathBuf, String> {
        let file = executable_name(name);
        if let Some(bundle) = &self.bundle {
            let candidate = bundle.join("bin").join(&file);
            if candidate.is_file() {
                return Ok(candidate);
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

fn findings_args<'a>(repo: &'a str, snapshot: &'a str) -> Vec<&'a str> {
    // Always verify the live checkout against the displayed generation. A
    // concurrent scan must not silently put another graph's findings on it.
    vec![
        "scan",
        "--analyzers",
        "architecture,semantic",
        "--repo",
        repo,
        "--json",
        "--snapshot",
        snapshot,
        "--verify-current",
    ]
}

fn load_analysis(
    config: &BackendConfig,
    repo_arg: &str,
    snapshot: &mut WorkspaceSnapshot,
) -> Result<(), String> {
    config
        .output
        .verbose("Loading workspace snapshot and diagnostics");
    let status = run_json(config, "arcana", &arcana_args(repo_arg, "status"))?;
    snapshot.needs_init = status["initialized"] == false && fresh_checkout(&config.repo);
    if status["recovery_pending"] == true {
        snapshot
            .warnings
            .push("An interrupted Arcana publication needs recovery. Run a scan.".into());
    }
    let Some(pin) = selected_graph(&config.repo, &status)? else {
        snapshot.findings_error = Some("No Arcana generation is available yet.".into());
        return Ok(());
    };
    if status["stale"] == true {
        snapshot
            .warnings
            .push("Source has changed since this publication. Scan to refresh.".into());
    }
    snapshot.warnings.extend(pin.warnings.iter().cloned());
    let graph = pin
        .graph
        .to_str()
        .ok_or("Arcana graph path is not UTF-8.")?;
    match load_map(&pin) {
        Ok(data) => snapshot.graph = data,
        Err(error) => snapshot.warnings.push(format!("Arcana graph: {error}")),
    }
    match run_json(config, "pitlord", &findings_args(repo_arg, graph)) {
        Ok(value) => snapshot.findings = parse_pitlord_findings(&value),
        Err(err) => {
            snapshot.findings_error = Some(err.clone());
            snapshot.warnings.push(format!("Pitlord scan: {err}"));
        }
    }
    snapshot.publication = Some(std::sync::Arc::new(pin));
    Ok(())
}

pub fn load_workspace(config: &BackendConfig) -> WorkspaceSnapshot {
    let mut snapshot = WorkspaceSnapshot {
        // Observe the head before loading. A racing publication must still
        // trigger a new live reload after this task finishes.
        observed_mtime: snapshot_mtime(&config.repo),
        adrs: load_adrs(&config.repo),
        ..Default::default()
    };
    let repo_arg = config.repo.to_string_lossy().into_owned();
    if let Err(err) = load_analysis(config, &repo_arg, &mut snapshot) {
        snapshot.findings_error = Some(err.clone());
        snapshot.warnings.push(format!("Arcana status: {err}"));
    }

    let mut docs = vec!["check", "--no-write-cache", "--repo", &repo_arg, "--json"];
    if let Some(graph) = snapshot.publication.as_ref().and_then(|p| p.graph.to_str()) {
        docs.extend(["--arcana", graph]);
    }
    match run_json(config, "scribe", &docs) {
        Ok(value) => snapshot.docs = parse_archivist_diagnostics(&value),
        Err(err) => {
            snapshot.docs_error = Some(err.clone());
            snapshot.warnings.push(format!("Archivist check: {err}"));
        }
    }

    let mut doctor_args = vec!["doctor", "--repo", &repo_arg, "--json"];
    let bundle_owned = config
        .bundle
        .as_ref()
        .map(|b| b.to_string_lossy().into_owned());
    if let Some(bundle_str) = bundle_owned.as_deref() {
        doctor_args.push("--bundle");
        doctor_args.push(bundle_str);
    }
    match run_json(config, "warlock-mcp", &doctor_args) {
        Ok(value) => snapshot.binaries = parse_doctor_binaries(&value),
        Err(err) => snapshot.warnings.push(format!("Doctor: {err}")),
    }

    config.output.detail(format_args!(
        "Workspace loaded (nodes={}, findings={}, documentation diagnostics={}, warnings={})",
        snapshot.graph.total_nodes,
        snapshot.findings.len(),
        snapshot.docs.len(),
        snapshot.warnings.len()
    ));
    snapshot
}

pub fn load_impact(
    publication: Option<&Pin>,
    node_id: &str,
    numeric_id: Option<u64>,
) -> Result<ImpactResult, String> {
    let Some(pin) = publication else {
        return Err("no Arcana generation loaded".to_owned());
    };
    let id = numeric_id.map_or_else(|| json!(node_id), |n| json!(n));
    let request = json!({"op": "impact", "node_id": id, "max_depth": 4});
    let session = pin.protocol().map_err(|e| e.to_string())?;
    let value = arcana_query(&session, request, &["dependents"])?;
    Ok(parse_impact(&value))
}

pub fn run_scan(config: &BackendConfig, initialize: bool) -> Result<WorkspaceSnapshot, String> {
    if initialize && !fresh_checkout(&config.repo) {
        return Err("Arcana state changed. Refresh before initializing.".into());
    }
    let repo = config.repo.to_string_lossy();
    let action = if initialize { "init" } else { "scan" };
    config
        .output
        .verbose(format_args!("Running arcana {action}"));
    run_checked(config, "arcana", &arcana_args(&repo, action))?;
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

const EXPORT_PAGE: usize = 100_000;
const ID_PAGE: usize = 10_000;

// Separate exports lose edges at page boundaries. Retrieve the real IDs from
// this same immutable snapshot, then pin them in the first page's export.
// Bound the extra page because Arcana materializes all its edges in memory.
fn overflow_ids(mut page: impl FnMut(usize) -> Result<Value, String>) -> Result<Vec<u64>, String> {
    let mut pins = Vec::new();
    let mut offset = EXPORT_PAGE;
    while pins.len() < EXPORT_PAGE {
        let result = page(offset)?;
        let nodes = result["nodes"].as_array().ok_or("Missing Arcana nodes")?;
        for n in nodes.iter().take(EXPORT_PAGE - pins.len()) {
            pins.push(n["node_id"].as_u64().ok_or("Missing Arcana node ID")?);
        }
        let Some(next) = result["next_offset"].as_u64() else {
            break;
        };
        if nodes.is_empty() || next != (offset + nodes.len()) as u64 {
            return Err("Invalid Arcana page boundary".into());
        }
        offset = next as usize;
    }
    Ok(pins)
}

fn load_map(pin: &Pin) -> Result<crate::model::GraphData, String> {
    let session = pin.protocol().map_err(|e| e.to_string())?;
    let pins = overflow_ids(|offset| {
        let mut page = arcana_query(
            &session,
            json!({"op":"list_nodes", "offset":offset, "limit":ID_PAGE}),
            &["nodes"],
        )?;
        Ok(page["result"].take())
    })?;
    let request = json!({"op":"export_graph", "limit":EXPORT_PAGE, "pinned_node_ids": pins});
    parse_graph_export(session.handle_line(&request.to_string()))
}

fn arcana_query(
    session: &ProtocolSnapshot,
    query: Value,
    fields: &[&str],
) -> Result<Value, String> {
    let value = validate_response(
        "arcana protocol",
        true,
        session.handle_line(&query.to_string()),
    )?;
    if !fields.iter().all(|key| value["result"][*key].is_array()) {
        return Err("Arcana returned incomplete graph data".to_owned());
    }
    Ok(value)
}

fn parse_stdout_json(tool: &str, output: &std::process::Output) -> Result<Value, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Ok(value) = serde_json::from_str::<Value>(stdout.trim()) {
        return validate_response(tool, output.status.success(), value);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if let Ok(error) = serde_json::from_str::<Value>(&stderr)
        && let Some(message) = error["message"].as_str()
    {
        return Err(message.to_owned());
    }
    Err(if stderr.is_empty() {
        format!("`{tool}` returned non-JSON output (exit {})", output.status)
    } else {
        stderr
    })
}

// A check with diagnostics or a doctor report with missing binaries can
// legitimately return a nonzero exit code. An error object is never a report.
fn validate_response(tool: &str, success: bool, value: Value) -> Result<Value, String> {
    let array = |field: &str| value.get(field).and_then(Value::as_array);
    let valid = match tool {
        "scribe" => {
            array("diagnostics").is_some_and(|a| !a.is_empty() || (success && value["ok"] == true))
        }
        "pitlord" => success && array("findings").is_some(),
        "warlock-mcp" => array("binaries").is_some_and(|a| !a.is_empty()),
        "arcana protocol" => success && value["ok"] == true && value["result"].is_object(),
        "arcana" => {
            success
                && value["schema"] == "arcana.status.v2"
                && value["initialized"].is_boolean()
                && value["stale"].is_boolean()
        }
        _ => success,
    };
    if valid {
        return Ok(value);
    }
    let reason = value
        .pointer("/error/message")
        .or_else(|| value.get("message"))
        .or_else(|| value.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("missing or invalid results");
    Err(format!("{tool}: {reason}"))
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

pub fn source_text(repo: &std::path::Path, rel_path: &str) -> Result<String, String> {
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
    let repo_root = std::fs::canonicalize(repo).map_err(|err| err.to_string())?;
    if !canonical.starts_with(&repo_root) || !canonical.is_file() {
        return Err(format!(
            "refusing to read `{rel_path}` outside the repository"
        ));
    }
    const MAX_SOURCE_BYTES: u64 = 4 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(&canonical)
        .and_then(|file| file.take(MAX_SOURCE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("Cannot read {rel_path}: {e}"))?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(format!("{rel_path} exceeds the 4 MiB preview limit"));
    }
    String::from_utf8(bytes).map_err(|_| format!("{rel_path} is not a UTF-8 text file"))
}

/// Read a bounded, line-numbered slice of `repo/<rel_path>` for the source
/// reader. Path traversal is rejected fail-closed; when `focus_line` is given
/// for a large file, the window is centered on it.
pub fn read_source_preview(
    repo: &std::path::Path,
    rel_path: &str,
    focus_line: Option<u64>,
) -> Result<SourceFile, String> {
    let text = source_text(repo, rel_path)?;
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
    let Ok(root) = repo.canonicalize() else {
        return docs;
    };
    for dir in [repo.join("docs/decisions"), repo.join("docs/adr")] {
        let Ok(dir) = dir.canonicalize() else {
            continue;
        };
        if !dir.starts_with(&root) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<_> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.path())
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
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(ADR_MAX_BYTES as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    let content = String::from_utf8_lossy(&bytes).into_owned();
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
    fn findings_always_require_the_displayed_live_generation() {
        let path = "/other store/v2/generations/abc/graph";
        let args = findings_args("repo", path);
        assert!(args.ends_with(&["--snapshot", path, "--verify-current"]));
        assert!(
            args.windows(2)
                .any(|a| a == ["--analyzers", "architecture,semantic"])
        );
    }

    #[test]
    fn only_a_versioned_head_drives_reloads() {
        let repo = unique_dir("state");
        for legacy in [".lexicon", ".arcana", ".warlock/lexicon", ".warlock/arcana"] {
            let path = repo.join(legacy);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("CURRENT"), "old").unwrap();
        }
        assert!(fresh_checkout(&repo));
        assert!(snapshot_mtime(&repo).is_none());
        let state = repo.join(".warlock/arcana/v2");
        fs::create_dir_all(&state).unwrap();
        assert!(fresh_checkout(&repo));
        fs::write(state.join("config.json"), "{}").unwrap();
        assert!(!fresh_checkout(&repo));
        assert!(snapshot_mtime(&repo).is_none());
        fs::write(state.join("CURRENT"), "new").unwrap();
        assert!(snapshot_mtime(&repo).is_some());
        fs::remove_dir_all(repo).unwrap();
    }

    #[test]
    fn only_unified_status_and_one_mutating_command_are_accepted() {
        assert_eq!(arcana_args("repo", "init"), ["init", "--repo", "repo"]);
        assert_eq!(arcana_args("repo", "scan"), ["scan", "--repo", "repo"]);
        assert_eq!(
            arcana_args("repo", "status"),
            ["status", "--repo", "repo", "--json"]
        );
        assert!(validate_response("arcana", true, json!({"synced":true})).is_err());
        assert!(validate_response("arcana", true, json!({"ok":true,"result":{}})).is_err());
        let status = json!({"schema":"arcana.status.v2","initialized":false,"stale":true});
        let response = validate_response("arcana", true, status).unwrap();
        assert!(selected_graph(Path::new("."), &response).unwrap().is_none());
        let incomplete = json!({"snapshot":"elsewhere"});
        assert!(selected_graph(Path::new("."), &incomplete).is_err());
    }

    #[test]
    fn displayed_graph_and_impact_keep_the_selected_generation_after_a_scan() {
        use arcana::{AdapterHost, Arcana, adapters::python::PythonAdapter};
        use std::sync::Arc;

        let root = unique_dir("publication");
        let repo = root.join("repo");
        let adapters = root.join("adapters");
        let state = repo.join(".warlock/arcana/v2");
        fs::create_dir(&repo).unwrap();
        fs::create_dir_all(adapters.join("python")).unwrap();
        let source = repo.join("example.py");
        fs::write(&source, "def ready():\n    return True\n").unwrap();
        let mut host = AdapterHost::new(&adapters);
        host.register("python", Arc::new(PythonAdapter));
        let (arcana, _) =
            Arcana::initialize_at(&repo, &state, host, Some(&["python".into()])).unwrap();
        let head = pin_repository(&repo, &state, None).unwrap();
        let mut status = json!({
            "snapshot": head.graph, "snapshot_id": head.snapshot_id, "generation": head.generation
        });
        drop(head);
        let pin = selected_graph(&repo, &status).unwrap().unwrap();
        status["snapshot_id"] = json!("mismatched");
        assert!(selected_graph(&repo, &status).is_err());
        fs::write(&source, "def changed():\n    return False\n").unwrap();
        arcana.scan().unwrap();
        assert_ne!(
            pin_repository(&repo, &state, None).unwrap().generation,
            pin.generation
        );
        let graph = load_map(&pin).unwrap();
        let ready = graph
            .nodes
            .iter()
            .find(|node| node.name == "ready")
            .unwrap();
        assert_eq!(ready.language_label(), "python");
        assert!(load_impact(Some(&pin), &ready.id, ready.node_id).is_ok());
        drop(pin);
        drop(arcana);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn graph_load_follows_overflow_pages_without_guessing_ids_or_looping() {
        let ids = overflow_ids(|offset| {
            Ok(match offset {
                100_000 => json!({"nodes":[{"node_id":71},{"node_id":92}], "next_offset":100002}),
                100_002 => json!({"nodes":[{"node_id":480}], "next_offset":null}),
                _ => panic!("unexpected offset"),
            })
        })
        .unwrap();
        assert_eq!(ids, [71, 92, 480]);
        assert!(overflow_ids(|_| Ok(json!({"nodes":[], "next_offset":100000}))).is_err());
        assert!(
            overflow_ids(|_| Ok(json!({"nodes":[]})))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn tool_errors_are_distinct_from_valid_reports_with_diagnostics() {
        let error = json!({"ok": false, "error": {"message": "stale graph"}});
        let message = validate_response("arcana", true, error).unwrap_err();
        assert!(message.contains("stale graph"));
        assert!(validate_response("pitlord", false, json!({"findings": []})).is_err());
        assert!(validate_response("scribe", false, json!({"diagnostics": []})).is_err());
        let report = json!({"ok": false, "diagnostics": [{"message": "broken link"}]});
        assert_eq!(
            validate_response("scribe", false, report.clone()),
            Ok(report)
        );
        let doctor = json!({"binaries": [{"name": "arcana", "found": false}]});
        assert_eq!(
            validate_response("warlock-mcp", false, doctor.clone()),
            Ok(doctor)
        );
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
            output: Default::default(),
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
