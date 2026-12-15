use serde_json::{Value, json};

use crate::{
    Error, Result,
    catalog::{Arguments, Fields},
    workspace::Workspace,
};

pub(crate) fn run(workspace: &Workspace, name: &str, args: &Fields) -> Result<Value> {
    let repo = workspace.root.to_string_lossy().into_owned();
    let mut cmd: Vec<String> = Vec::new();
    let mut gate_mode = false;

    match name {
        "warlock_archivist_status" => {
            cmd.extend(["status".into(), "--repo".into(), repo, "--json".into()]);
        }
        "warlock_archivist_check" => {
            gate_mode = true;
            cmd.extend(["check".into(), "--repo".into(), repo, "--json".into()]);
            if let Some(snap_dir) = resolve_arcana_dir(workspace, args) {
                cmd.extend(["--arcana".into(), snap_dir]);
            }
        }
        "warlock_archivist_search" => {
            let query = args
                .word("query")
                .ok_or_else(|| Error::new("invalid_arguments", "query is required"))?;
            let limit = args.number("limit", 10);
            cmd.extend([
                "search".into(),
                "--repo".into(),
                repo,
                "--limit".into(),
                limit.to_string(),
                "--json".into(),
                query.to_owned(),
            ]);
        }
        "warlock_archivist_get" => {
            let path = args
                .word("path")
                .ok_or_else(|| Error::new("invalid_arguments", "path is required"))?;
            let from = args.number("from", 1);
            let lines = args.number("lines", 40);
            cmd.extend([
                "get".into(),
                "--repo".into(),
                repo,
                "--from".into(),
                from.to_string(),
                "--lines".into(),
                lines.to_string(),
                "--json".into(),
                path.to_owned(),
            ]);
        }
        "warlock_archivist_sync" => {
            cmd.extend(["sync".into(), "--repo".into(), repo, "--json".into()]);
            if args.enabled("dry_run") {
                cmd.push("--dry-run".into());
            }
            if args.enabled("fix_frontmatter") {
                cmd.push("--fix-frontmatter".into());
            }
        }
        "warlock_archivist_mv" => {
            let from = args
                .word("from")
                .ok_or_else(|| Error::new("invalid_arguments", "from is required"))?;
            let to = args
                .word("to")
                .ok_or_else(|| Error::new("invalid_arguments", "to is required"))?;
            cmd.extend([
                "mv".into(),
                "--repo".into(),
                repo,
                "--json".into(),
                from.to_owned(),
                to.to_owned(),
            ]);
        }
        "warlock_archivist_codemap" => {
            let action = args.word("action").unwrap_or("reverse-index");
            cmd.extend(["codemap".into(), action.to_owned(), "--repo".into(), repo, "--json".into()]);
            if matches!(action, "verify" | "recommend") {
                gate_mode = action == "verify";
                let snap_dir = resolve_arcana_dir(workspace, args).ok_or_else(|| {
                    Error::new(
                        "missing_snapshot",
                        "No published Arcana snapshot found; run warlock_arcana_sync first or pass arcana_dir.",
                    )
                })?;
                cmd.extend(["--arcana".into(), snap_dir]);
                if action == "recommend" {
                    let path = args.word("path").ok_or_else(|| {
                        Error::new("invalid_arguments", "path is required for codemap recommend")
                    })?;
                    cmd.push(path.to_owned());
                }
            }
        }
        "warlock_archivist_review" => {
            let action = args.word("action").unwrap_or("list");
            cmd.extend([
                "review".into(),
                action.to_owned(),
                "--repo".into(),
                repo,
                "--json".into(),
            ]);
        }
        "warlock_archivist_undo" => {
            cmd.extend(["undo".into(), "--repo".into(), repo, "--json".into()]);
        }
        other => {
            return Err(Error::new(
                "unknown_tool",
                format!("unsupported Archivist operation {other}"),
            ));
        }
    }

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let exit_code = archivist_cli::run(cmd, &mut stdout, &mut stderr);
    let out_str = String::from_utf8_lossy(&stdout).trim().to_owned();
    let err_str = String::from_utf8_lossy(&stderr).trim().to_owned();

    if exit_code != 0 && !(gate_mode && exit_code == 1) {
        let message = if !err_str.is_empty() {
            err_str
        } else if !out_str.is_empty() {
            out_str
        } else {
            format!("scribe exited with status {exit_code}")
        };
        return Err(Error::new("command_failed", message));
    }

    let payload: Value = if out_str.is_empty() {
        json!({})
    } else {
        serde_json::from_str(&out_str).unwrap_or_else(|_| json!({ "output": out_str }))
    };

    if gate_mode {
        return Ok(json!({
            "passed": exit_code == 0,
            "exit_code": exit_code,
            "result": payload,
        }));
    }
    Ok(payload)
}

fn resolve_arcana_dir(workspace: &Workspace, args: &Fields) -> Option<String> {
    if let Some(rel) = args.word("arcana_dir") {
        return Some(workspace.root.join(rel).to_string_lossy().into_owned());
    }
    // Check default `.warlock/arcana` then legacy `.arcana` for a published `repository.manifest`.
    for candidate in [".warlock/arcana", ".arcana"] {
        let dir = workspace.root.join(candidate);
        if dir.join("repository.manifest").is_file() {
            return Some(dir.to_string_lossy().into_owned());
        }
    }
    None
}
