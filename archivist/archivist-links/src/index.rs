use std::fs;
use std::path::Path;

use archivist_core::config::Config;
use archivist_core::diagnostics::ArchivistError;
use archivist_core::markdown::parse_markdown;
use archivist_core::model::{DocsTree, FileUpdate, FolderInfo, ReconcileResult};

/// Plans deterministic `INDEX.md` updates for every folder in `tree`.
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
        let rendered = render_folder_index(tree, folder, config);
        if existing.as_deref() != Some(rendered.as_str()) {
            result.updates.push(FileUpdate {
                path: folder.index_path.clone(),
                old_text: existing,
                new_text: rendered,
            });
            result.messages.push(format!(
                "update index {}",
                folder.index_path.display()
            ));
        }
    }
    Ok(result)
}

fn render_folder_index(tree: &DocsTree, folder: &FolderInfo, config: &Config) -> String {
    let folder_title = folder
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .map(title_case)
        .unwrap_or_else(|| "Documentation".to_owned());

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

    if !folder.direct_files.is_empty() {
        out.push_str(&format!("## {}\n\n", config.sections.files_heading));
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
            out.push_str(&format!("- [{title}]({name})\n"));
        }
        out.push('\n');
    }

    if !folder.stub_files.is_empty() {
        out.push_str(&format!("## {}\n\n", config.sections.stubs_heading));
        for file in &folder.stub_files {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("stub.md");
            let stem = file.file_stem().and_then(|n| n.to_str()).unwrap_or(name);
            out.push_str(&format!("- [{stem}]({name})\n"));
        }
        out.push('\n');
    }

    if !folder.subfolders.is_empty() {
        out.push_str(&format!("## {}\n\n", config.sections.folders_heading));
        for sub in &folder.subfolders {
            let name = sub.file_name().and_then(|n| n.to_str()).unwrap_or("folder");
            let label = title_case(name);
            out.push_str(&format!("- [{label}]({name}/{})\n", config.index_file));
        }
        out.push('\n');
    }

    while out.ends_with("\n\n") {
        out.pop();
    }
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
