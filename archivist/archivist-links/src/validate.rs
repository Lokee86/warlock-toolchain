use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

use archivist_core::diagnostics::{ArchivistError, Diagnostic};
use archivist_core::markdown::{LinkKind, MarkdownLink, parse_markdown};
use archivist_core::model::{DocsTree, FileUpdate, ReconcileResult};
use archivist_core::pathutil::clean_path;

/// Validates all local Markdown links and heading fragments across `tree`, and
/// reports orphaned documents not referenced by any other file or `INDEX.md`.
pub fn validate_links(tree: &DocsTree) -> Result<Vec<Diagnostic>, ArchivistError> {
    let all_docs = collect_all_markdown_files(tree);
    let mut slug_index: HashMap<PathBuf, BTreeSet<String>> = HashMap::new();
    let mut inbound_refs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut diagnostics = Vec::new();

    for path in &all_docs {
        let text = fs::read_to_string(path)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
        let parsed = parse_markdown(&text, stem);
        slug_index.insert(
            clean_path(path),
            parsed.headings.into_iter().map(|h| h.slug).collect(),
        );
    }

    for path in &all_docs {
        let text = fs::read_to_string(path)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
        let parsed = parse_markdown(&text, stem);
        let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));

        for link in parsed.links {
            if is_external_target(&link.target) {
                continue;
            }
            let target_path = if link.target.is_empty() {
                clean_path(path)
            } else {
                clean_path(&parent_dir.join(&link.target))
            };
            if !target_path.exists() {
                diagnostics.push(
                    Diagnostic::error(
                        "LINK_BROKEN_TARGET",
                        format!("broken local link target '{}'", link.target),
                    )
                    .with_location(path, Some(link.line)),
                );
                continue;
            }
            inbound_refs.insert(target_path.clone());
            if let Some(fragment) = link.fragment
                && !fragment.is_empty()
                && let Some(slugs) = slug_index.get(&target_path)
                && !slugs.contains(&fragment)
            {
                diagnostics.push(
                    Diagnostic::error(
                        "LINK_BROKEN_FRAGMENT",
                        format!(
                            "heading fragment '#{fragment}' not found in '{}'",
                            target_path.display()
                        ),
                    )
                    .with_location(path, Some(link.line)),
                );
            }
        }
    }

    for folder in tree.folders.values() {
        for file in &folder.direct_files {
            if !inbound_refs.contains(&clean_path(file)) {
                diagnostics.push(
                    Diagnostic::warning(
                        "DOC_ORPHAN",
                        "document is not linked from any index or sibling document",
                    )
                    .with_location(file, None),
                );
            }
        }
    }

    Ok(diagnostics)
}

/// Plans deterministic repairs for broken local links when a unique target with
/// the same filename exists elsewhere in `tree`.
pub fn plan_link_repairs(tree: &DocsTree) -> Result<ReconcileResult, ArchivistError> {
    let all_docs = collect_all_markdown_files(tree);
    let mut by_filename: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for path in &all_docs {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            by_filename
                .entry(name.to_owned())
                .or_default()
                .push(clean_path(path));
        }
    }

    let mut result = ReconcileResult::default();
    for path in &all_docs {
        let old_text = fs::read_to_string(path)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
        let parsed = parse_markdown(&old_text, stem);
        let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let mut new_text = old_text.clone();
        let mut changed = false;

        for link in parsed.links {
            if is_external_target(&link.target) || link.target.is_empty() {
                continue;
            }
            let resolved = clean_path(&parent_dir.join(&link.target));
            if resolved.exists() {
                continue;
            }
            let Some(file_name) = Path::new(&link.target)
                .file_name()
                .and_then(|n| n.to_str())
            else {
                continue;
            };
            if let Some(candidates) = by_filename.get(file_name)
                && candidates.len() == 1
            {
                let rel = relative_path(parent_dir, &candidates[0]);
                if rewrite_link_in_text(&mut new_text, &link, &rel) {
                    changed = true;
                }
            }
        }

        if changed {
            result.updates.push(FileUpdate {
                path: path.clone(),
                old_text: Some(old_text),
                new_text,
            });
            result
                .messages
                .push(format!("repair links in {}", path.display()));
        }
    }
    Ok(result)
}

pub(crate) fn collect_all_markdown_files(tree: &DocsTree) -> Vec<PathBuf> {
    let mut files = BTreeSet::new();
    for folder in tree.folders.values() {
        if folder.index_path.is_file() {
            files.insert(folder.index_path.clone());
        }
        for file in &folder.direct_files {
            files.insert(file.clone());
        }
        for file in &folder.stub_files {
            files.insert(file.clone());
        }
    }
    files.into_iter().collect()
}

pub(crate) fn is_external_target(target: &str) -> bool {
    target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
        || target.starts_with("file://")
}

pub(crate) fn rewrite_link_in_text(
    text: &mut String,
    link: &MarkdownLink,
    new_rel: &str,
) -> bool {
    let old_dest = match &link.fragment {
        Some(frag) => format!("{}#{frag}", link.target),
        None => link.target.clone(),
    };
    let new_dest = match &link.fragment {
        Some(frag) => format!("{new_rel}#{frag}"),
        None => new_rel.to_owned(),
    };
    match link.kind {
        LinkKind::Inline => {
            let old_raw = format!("]({old_dest})");
            let new_raw = format!("]({new_dest})");
            if text.contains(&old_raw) {
                *text = text.replace(&old_raw, &new_raw);
                return true;
            }
            false
        }
        LinkKind::Reference | LinkKind::ReferenceDef => {
            let old_raw = format!("]: {old_dest}");
            let new_raw = format!("]: {new_dest}");
            if text.contains(&old_raw) {
                *text = text.replace(&old_raw, &new_raw);
                return true;
            }
            false
        }
        LinkKind::Html => {
            for quote in ['"', '\''] {
                let old_raw = format!("href={quote}{old_dest}{quote}");
                let new_raw = format!("href={quote}{new_dest}{quote}");
                if text.contains(&old_raw) {
                    *text = text.replace(&old_raw, &new_raw);
                    return true;
                }
            }
            false
        }
    }
}

pub(crate) fn relative_path(from_dir: &Path, to_file: &Path) -> String {
    let from = clean_path(from_dir);
    let to = clean_path(to_file);
    let from_parts: Vec<Component<'_>> = from.components().collect();
    let to_parts: Vec<Component<'_>> = to.components().collect();

    let mut common = 0usize;
    while common < from_parts.len()
        && common < to_parts.len()
        && from_parts[common] == to_parts[common]
    {
        common += 1;
    }

    let mut rel = Vec::new();
    for _ in common..from_parts.len() {
        rel.push("..".to_owned());
    }
    for comp in &to_parts[common..] {
        rel.push(comp.as_os_str().to_string_lossy().into_owned());
    }
    rel.join("/")
}
