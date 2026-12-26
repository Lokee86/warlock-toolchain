//! `scribe review` subcommands: queue listing/clearing plus persisted review
//! decisions (`decline`, `declined`, `reconsider`, `select`).

use std::io::Write;
use std::path::{Path, PathBuf};

use archivist_core::{StateLock, WriteOptions, apply_updates_with_options, state_root};
use archivist_links::{DeclinedDecisions, ReviewLedger, ReviewQueue, plan_link_rewrite};
use serde_json::json;

use crate::{ExitClass, io_err, map_err, parse_common_flags, repo_path};

type CmdResult = Result<i32, (ExitClass, String)>;

fn usage_error(message: impl Into<String>) -> (ExitClass, String) {
    (ExitClass::UsageError, message.into())
}

struct DecisionFlags {
    repo: PathBuf,
    json_mode: bool,
    source: Option<String>,
    link: Option<String>,
    reason: Option<String>,
    target: Option<String>,
}

fn parse_decision_flags(args: &[String]) -> Result<DecisionFlags, (ExitClass, String)> {
    let mut flags = DecisionFlags {
        repo: std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string()))?,
        json_mode: false,
        source: None,
        link: None,
        reason: None,
        target: None,
    };
    let mut i = 0;
    while i < args.len() {
        let value = |i: usize| -> Result<&String, (ExitClass, String)> {
            args.get(i + 1)
                .ok_or_else(|| usage_error(format!("{} requires a value", args[i])))
        };
        match args[i].as_str() {
            "--repo" => flags.repo = repo_path(value(i)?)?,
            "--source" => flags.source = Some(value(i)?.clone()),
            "--link" => flags.link = Some(value(i)?.clone()),
            "--reason" => flags.reason = Some(value(i)?.clone()),
            "--target" => flags.target = Some(value(i)?.clone()),
            "--json" => {
                flags.json_mode = true;
                i += 1;
                continue;
            }
            other => return Err(usage_error(format!("unknown flag {other}"))),
        }
        i += 2;
    }
    Ok(flags)
}

pub fn cmd_review(args: &[String], stdout: &mut dyn Write) -> CmdResult {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(usage_error(
            "review requires a subcommand: list | clear | decline | declined | reconsider | select",
        ));
    };
    match sub {
        "list" | "clear" => cmd_queue(sub, &args[1..], stdout),
        "decline" => cmd_decline(&args[1..], stdout),
        "declined" => cmd_declined(&args[1..], stdout),
        "reconsider" => cmd_reconsider(&args[1..], stdout),
        "select" => cmd_select(&args[1..], stdout),
        other => Err(usage_error(format!("unknown review subcommand {other:?}"))),
    }
}

fn cmd_queue(sub: &str, tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let (repo, _, json_mode) = parse_common_flags(tail)?;
    let state = state_root(&repo);
    match sub {
        "list" => {
            let queue = ReviewQueue::load(&state).map_err(map_err)?;
            if json_mode {
                let _ = writeln!(stdout, "{}", serde_json::to_string_pretty(&queue).unwrap());
            } else if queue.items.is_empty() {
                let _ = writeln!(stdout, "review queue: empty");
            } else {
                for item in &queue.items {
                    let _ = writeln!(
                        stdout,
                        "{}: {}:{} broken '{}' ({} candidate(s))",
                        item.id,
                        item.source_file.display(),
                        item.line,
                        item.broken_target,
                        item.candidates.len()
                    );
                }
            }
            Ok(0)
        }
        "clear" => {
            let _lock = StateLock::acquire(&state).map_err(io_err)?;
            ReviewQueue::default().save(&state).map_err(map_err)?;
            if json_mode {
                let _ = writeln!(stdout, "{{\"cleared\":true}}");
            } else {
                let _ = writeln!(stdout, "review queue cleared");
            }
            Ok(0)
        }
        _ => unreachable!(),
    }
}

fn cmd_decline(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let flags = parse_decision_flags(tail)?;
    let source = flags
        .source
        .ok_or_else(|| usage_error("review decline requires --source <file>"))?;
    let link = flags
        .link
        .ok_or_else(|| usage_error("review decline requires --link <raw>"))?;
    let reason = flags
        .reason
        .ok_or_else(|| usage_error("review decline requires --reason <text>"))?;
    let state = state_root(&flags.repo);
    let source_rel = PathBuf::from(&source);

    let queue = ReviewQueue::load(&state).map_err(map_err)?;
    let candidate = queue
        .items
        .iter()
        .find(|item| item.source_file.ends_with(&source_rel) && item.broken_target == link)
        .map(|item| {
            item.candidates
                .iter()
                .map(|c| c.display().to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();

    let mut declined = DeclinedDecisions::load(&state).map_err(map_err)?;
    declined.decline(source_rel.clone(), link.clone(), candidate, reason);
    declined.save(&state).map_err(map_err)?;
    if flags.json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "declined": true,
                "source": source_rel,
                "link": link,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(stdout, "declined `{link}` in {}", source_rel.display());
    }
    Ok(0)
}

fn cmd_declined(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let (repo, _, json_mode) = parse_common_flags(tail)?;
    let declined = DeclinedDecisions::load(&state_root(&repo)).map_err(map_err)?;
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&declined).unwrap()
        );
    } else if declined.items.is_empty() {
        let _ = writeln!(stdout, "declined decisions: none");
    } else {
        for item in &declined.items {
            let _ = writeln!(
                stdout,
                "{}: `{}` declined ({})",
                item.source_file.display(),
                item.raw_link,
                item.reason
            );
        }
    }
    Ok(0)
}

fn cmd_reconsider(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let flags = parse_decision_flags(tail)?;
    let source = flags
        .source
        .ok_or_else(|| usage_error("review reconsider requires --source <file>"))?;
    let link = flags
        .link
        .ok_or_else(|| usage_error("review reconsider requires --link <raw>"))?;
    let state = state_root(&flags.repo);
    let mut declined = DeclinedDecisions::load(&state).map_err(map_err)?;
    let removed = declined.reconsider(Path::new(&source), &link);
    declined.save(&state).map_err(map_err)?;
    if flags.json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({ "removed": removed })).unwrap()
        );
    } else {
        let _ = writeln!(
            stdout,
            "reconsidered `{link}` in {source} ({removed} decision(s) removed)"
        );
    }
    Ok(0)
}

fn apply_selected_update(
    repo: &Path,
    config: &archivist_core::Config,
    state: &Path,
    update: &archivist_core::FileUpdate,
    description: String,
) -> Result<(), (ExitClass, String)> {
    let _lock = archivist_core::filetxn::lock_documents(repo, config, state).map_err(map_err)?;
    let mut ledger = ReviewLedger::load(state).map_err(map_err)?;
    let receipts = apply_updates_with_options(
        repo,
        std::slice::from_ref(update),
        &WriteOptions::from_io_config(&config.io),
        Some(state),
    )
    .map_err(map_err)?;
    ledger.record(
        description,
        std::slice::from_ref(update),
        &receipts,
        config.review.undo_depth,
    );
    ledger.save(state).map_err(map_err)
}

/// Rewrites the single ambiguous link matched by `--source` + `--link` to the
/// `--target` resolution, recording the change in `ReviewLedger` for undo.
fn cmd_select(tail: &[String], stdout: &mut dyn Write) -> CmdResult {
    let flags = parse_decision_flags(tail)?;
    let source = flags
        .source
        .ok_or_else(|| usage_error("review select requires --source <file>"))?;
    let link = flags
        .link
        .ok_or_else(|| usage_error("review select requires --link <raw>"))?;
    let target = flags
        .target
        .ok_or_else(|| usage_error("review select requires --target <resolved>"))?;

    let (config, _) = archivist_core::Config::load(&flags.repo).map_err(map_err)?;
    let state = state_root(&flags.repo);
    let source_abs = archivist_core::verify_no_symlink_components(&flags.repo, Path::new(&source))
        .map_err(io_err)?;
    let update = plan_link_rewrite(&source_abs, &link, &target).map_err(map_err)?;

    apply_selected_update(
        &flags.repo,
        &config,
        &state,
        &update,
        format!("review: select `{link}` -> `{target}`"),
    )?;

    let mut declined = DeclinedDecisions::load(&state).map_err(map_err)?;
    if declined.reconsider(Path::new(&source), &link) > 0 {
        declined.save(&state).map_err(map_err)?;
    }

    if flags.json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "selected": true,
                "source": source,
                "link": link,
                "target": target,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(stdout, "selected `{target}` for `{link}` in {source}");
    }
    Ok(0)
}
