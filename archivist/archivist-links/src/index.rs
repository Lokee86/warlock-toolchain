use std::collections::BTreeMap;
use std::fs;

use archivist_core::config::Config;
use archivist_core::diagnostics::ArchivistError;
use archivist_core::markdown::parse_markdown;
use archivist_core::model::{DocsTree, FileUpdate, FolderInfo, ReconcileResult};

/// Plans deterministic `INDEX.md` updates for every folder in `tree`,
/// preserving hand-written prose outside managed marker blocks and custom
/// per-entry descriptions (`- [Title](file.md) - description`).
pub fn plan_indexes(tree: &DocsTree, config: &Config) -> Result<ReconcileResult, ArchivistError> {
    let mut result = ReconcileResult::default();
    if !config.index.enabled {
        return Ok(result);
    }
    for folder in tree.folders.values() {
        let existing = match fs::read_to_string(&folder.index_path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        let rendered = reconcile_folder_index(tree, folder, config, existing.as_deref());
        if existing.as_deref() != Some(rendered.as_str()) {
            result.updates.push(FileUpdate {
                path: folder.index_path.clone(),
                old_text: existing,
                new_text: rendered,
            });
            result
                .messages
                .push(format!("update index {}", folder.index_path.display()));
        }
    }
    Ok(result)
}

fn reconcile_folder_index(
    tree: &DocsTree,
    folder: &FolderInfo,
    config: &Config,
    existing: Option<&str>,
) -> String {
    let descriptions = existing.map(extract_entry_descriptions).unwrap_or_default();

    let files_body = render_files_body(folder, &descriptions);
    let stubs_body = render_stubs_body(folder, &descriptions);
    let folders_body = render_folders_body(folder, config, &descriptions);

    // If existing file already has managed markers (configured prefix or legacy demon-docs),
    // splice in-place to preserve all hand-written prose outside the markers.
    if let Some(text) = existing {
        let active_prefix = if has_any_marker(text, &config.markers.prefix) {
            Some(config.markers.prefix.as_str())
        } else if has_any_marker(text, "demon-docs") {
            Some("demon-docs")
        } else {
            None
        };
        if let Some(prefix) = active_prefix {
            let mut updated = text.to_owned();
            updated = splice_marker_block(&updated, prefix, "files", &files_body);
            updated = splice_marker_block(&updated, prefix, "stubs", &stubs_body);
            updated = splice_marker_block(&updated, prefix, "folders", &folders_body);
            return updated;
        }
        // A nonempty page without managed regions belongs to the author.
        if !text.trim().is_empty() {
            return text.to_owned();
        }
    }

    render_fresh_index(
        tree,
        folder,
        config,
        &files_body,
        &stubs_body,
        &folders_body,
    )
}

fn render_fresh_index(
    tree: &DocsTree,
    folder: &FolderInfo,
    config: &Config,
    files_body: &str,
    stubs_body: &str,
    folders_body: &str,
) -> String {
    let folder_title = folder
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .map(title_case)
        .unwrap_or_else(|| "Documentation".to_owned());

    let prefix = &config.markers.prefix;
    let mut out = String::new();
    out.push_str(&format!("# {folder_title}\n\n"));

    if config.parent_link.folder_indexes && folder.path != tree.root {
        let parent_name = folder
            .path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(title_case)
            .unwrap_or_else(|| "Index".to_owned());
        out.push_str(&format!(
            "{}: [{}](../{})\n\n",
            config.parent_link.label, parent_name, config.index_file
        ));
    }

    if !files_body.is_empty() {
        out.push_str(&format!(
            "## {}\n\n<!-- {prefix}:files:start -->\n{files_body}<!-- {prefix}:files:end -->\n\n",
            config.sections.files_heading
        ));
    }

    if !stubs_body.is_empty() {
        out.push_str(&format!(
            "## {}\n\n<!-- {prefix}:stubs:start -->\n{stubs_body}<!-- {prefix}:stubs:end -->\n\n",
            config.sections.stubs_heading
        ));
    }

    if !folders_body.is_empty() {
        out.push_str(&format!(
            "## {}\n\n<!-- {prefix}:folders:start -->\n{folders_body}<!-- {prefix}:folders:end -->\n\n",
            config.sections.folders_heading
        ));
    }

    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

fn render_files_body(folder: &FolderInfo, descriptions: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for file in &folder.direct_files {
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.md");
        let stem = file.file_stem().and_then(|n| n.to_str()).unwrap_or(name);
        let title = fs::read_to_string(file)
            .ok()
            .map(|text| parse_markdown(&text, stem).title)
            .unwrap_or_else(|| stem.to_owned());
        out.push_str(&format_entry(&title, name, descriptions.get(name)));
    }
    out
}

fn render_stubs_body(folder: &FolderInfo, descriptions: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for file in &folder.stub_files {
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("stub.md");
        let stem = file.file_stem().and_then(|n| n.to_str()).unwrap_or(name);
        out.push_str(&format_entry(stem, name, descriptions.get(name)));
    }
    out
}

fn render_folders_body(
    folder: &FolderInfo,
    config: &Config,
    descriptions: &BTreeMap<String, String>,
) -> String {
    let mut out = String::new();
    for sub in &folder.subfolders {
        let name = sub.file_name().and_then(|n| n.to_str()).unwrap_or("folder");
        let label = title_case(name);
        let target = format!("{name}/{}", config.index_file);
        out.push_str(&format_entry(&label, &target, descriptions.get(&target)));
    }
    out
}

fn format_entry(label: &str, target: &str, desc: Option<&String>) -> String {
    match desc {
        Some(d) if !d.is_empty() => format!("- [{label}]({target}) - {d}\n"),
        _ => format!("- [{label}]({target})\n"),
    }
}

/// Extracts `target -> description` from lines matching `- [Title](target) - description`.
fn extract_entry_descriptions(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("- [") else {
            continue;
        };
        let Some(after_label) = rest.find("](").map(|i| &rest[i + 2..]) else {
            continue;
        };
        let Some(close_paren) = after_label.find(')') else {
            continue;
        };
        let target = after_label[..close_paren].trim();
        let tail = after_label[close_paren + 1..].trim();
        if let Some(desc) = tail.strip_prefix("- ") {
            let desc = desc.trim();
            if !target.is_empty() && !desc.is_empty() {
                map.insert(target.to_owned(), desc.to_owned());
            }
        }
    }
    map
}

fn has_any_marker(text: &str, prefix: &str) -> bool {
    ["files", "stubs", "folders"]
        .iter()
        .any(|sec| text.contains(&format!("<!-- {prefix}:{sec}:start -->")))
}

fn splice_marker_block(text: &str, prefix: &str, section: &str, body: &str) -> String {
    let start_tag = format!("<!-- {prefix}:{section}:start -->");
    let end_tag = format!("<!-- {prefix}:{section}:end -->");
    let Some(start_idx) = text.find(&start_tag) else {
        return text.to_owned();
    };
    let after_start = start_idx + start_tag.len();
    let Some(rel_end) = text[after_start..].find(&end_tag) else {
        return text.to_owned();
    };
    let end_idx = after_start + rel_end;
    let mut out = String::with_capacity(text.len() + body.len());
    out.push_str(&text[..after_start]);
    out.push('\n');
    out.push_str(body);
    out.push_str(&text[end_idx..]);
    out
}

fn title_case(raw: &str) -> String {
    raw.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
