use std::fs;
use std::path::Path;

use archivist_core::diagnostics::ArchivistError;
use archivist_core::markdown::parse_markdown;
use archivist_core::model::{DocsTree, FileUpdate, ReconcileResult};
use archivist_core::pathutil::{clean_path, verify_no_symlink_components};

use crate::validate::{
    collect_all_markdown_files, is_external_target, relative_path, rewrite_link_in_text,
};

/// Plans a link-aware move of `from` to `to`, rewriting all inbound relative
/// links across `tree` and updating relative links inside the moved document.
pub fn plan_move(
    tree: &DocsTree,
    from: &Path,
    to: &Path,
) -> Result<ReconcileResult, ArchivistError> {
    let from_clean = verify_no_symlink_components(&tree.root, from)?;
    let to_clean = verify_no_symlink_components(&tree.root, to)?;
    let files = collect_all_markdown_files(tree);
    if !files.contains(&from_clean) {
        return Err(ArchivistError::UnsafePath(format!(
            "not a scanned document: {}",
            from.display()
        )));
    }
    if to_clean.try_exists()? {
        return Err(ArchivistError::Conflict(format!(
            "destination already exists: {}",
            to.display()
        )));
    }
    let moved_old = fs::read_to_string(&from_clean)?;
    let from_dir = from_clean.parent().unwrap_or_else(|| Path::new("."));
    let to_dir = to_clean.parent().unwrap_or_else(|| Path::new("."));

    // Rewrite outbound relative links inside the moved file.
    let mut moved_new = moved_old.clone();
    let stem = from_clean
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("doc");
    for link in parse_markdown(&moved_old, stem).links.into_iter().rev() {
        if is_external_target(&link.target) || link.target.is_empty() {
            continue;
        }
        let target_abs = clean_path(&from_dir.join(&link.target));
        let new_rel = relative_path(
            to_dir,
            if target_abs == from_clean {
                &to_clean
            } else {
                &target_abs
            },
        );
        if new_rel != link.target {
            rewrite_link_in_text(&mut moved_new, &link, &new_rel);
        }
    }

    let mut result = ReconcileResult::default();
    result.updates.push(FileUpdate {
        path: to_clean.clone(),
        old_text: None,
        new_text: moved_new,
    });
    result.messages.push(format!(
        "move {} -> {}",
        from_clean.display(),
        to_clean.display()
    ));

    // Rewrite inbound links in all other documents in `tree`.
    for doc_path in files {
        if clean_path(&doc_path) == from_clean {
            continue;
        }
        let old_text = fs::read_to_string(&doc_path)?;
        let doc_dir = doc_path.parent().unwrap_or_else(|| Path::new("."));
        let doc_stem = doc_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("doc");
        let mut new_text = old_text.clone();
        let mut changed = false;

        for link in parse_markdown(&old_text, doc_stem).links.into_iter().rev() {
            if is_external_target(&link.target) || link.target.is_empty() {
                continue;
            }
            if clean_path(&doc_dir.join(&link.target)) == from_clean {
                let new_rel = relative_path(doc_dir, &to_clean);
                if rewrite_link_in_text(&mut new_text, &link, &new_rel) {
                    changed = true;
                }
            }
        }
        if changed {
            result.updates.push(FileUpdate {
                path: doc_path.clone(),
                old_text: Some(old_text),
                new_text,
            });
            result
                .messages
                .push(format!("rewrite inbound links in {}", doc_path.display()));
        }
    }

    Ok(result)
}
