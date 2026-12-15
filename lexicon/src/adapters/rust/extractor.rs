use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::contract::stable_id;
use super::items::{self, ModuleScope};
use super::model::{Context, CrateContext};
use super::paths::{comparable_path, relative_path, span_value};

pub(crate) fn extract(context: &mut Context, unloadable_manifests: &[PathBuf]) {
    let crates = context.crates.clone();
    let mut active = HashSet::new();
    for crate_context in &crates {
        if context.sources.contains_key(&crate_context.root) {
            process_file(
                context,
                &crate_context.root,
                &crate_context.node_id,
                &crate_context.qn,
                crate_context,
                true,
                &mut active,
            );
        }
    }
    let processed: HashSet<_> = context.processed.iter().map(|(path, _)| path).collect();
    let remaining: Vec<PathBuf> = context
        .sources
        .keys()
        .filter(|path| !processed.contains(path))
        .cloned()
        .collect();
    if !remaining.is_empty() {
        let crate_roots: Vec<String> = crates
            .iter()
            .map(|candidate| dir_key(&candidate.package_root))
            .collect();
        let unloadable_roots: Vec<String> = unloadable_manifests
            .iter()
            .filter_map(|manifest| {
                let canonical =
                    std::fs::canonicalize(manifest).unwrap_or_else(|_| manifest.clone());
                canonical.parent().map(dir_key)
            })
            .collect();
        for path in remaining {
            let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            let path_key = comparable_path(&canonical);
            let nearest_loaded = crates
                .iter()
                .zip(&crate_roots)
                .filter(|(_, root)| path_within_dir(&path_key, root))
                .max_by_key(|(_, root)| root.len());
            let nearest_unloadable = unloadable_roots
                .iter()
                .filter(|root| path_within_dir(&path_key, root))
                .map(String::len)
                .max();
            if let Some(unloadable_len) = nearest_unloadable
                && nearest_loaded.is_none_or(|(_, loaded_root)| unloadable_len >= loaded_root.len())
            {
                continue;
            }
            if let Some((crate_context, _)) = nearest_loaded {
                process_file(
                    context,
                    &path,
                    &crate_context.node_id,
                    &crate_context.qn,
                    crate_context,
                    false,
                    &mut active,
                );
            } else {
                context.facts.add_unresolved(
                    &stable_id("rust", "repository", &context.repository),
                    "contains",
                    &relative_path(&context.repo, &path),
                    "unsupported-form",
                    None,
                );
            }
        }
    }
    crate::adapters::rust::relationships::finalize_structure(context);
}

fn dir_key(dir: &Path) -> String {
    comparable_path(dir).trim_end_matches('/').to_owned()
}

fn path_within_dir(path_key: &str, dir_key: &str) -> bool {
    path_key == dir_key
        || path_key
            .strip_prefix(dir_key)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn process_file(
    context: &mut Context,
    path: &Path,
    owner: &str,
    module: &str,
    crate_context: &CrateContext,
    directory_is_parent: bool,
    active: &mut HashSet<PathBuf>,
) {
    if active.contains(path) {
        context.facts.add_unresolved(
            owner,
            "contains",
            &relative_path(&context.repo, path),
            "unsupported-form",
            None,
        );
        return;
    }
    if !context
        .processed
        .insert((path.to_path_buf(), module.to_string()))
    {
        return;
    }
    let Some(source) = context.sources.get(path).cloned() else {
        if !context.incremental {
            context.facts.add_unresolved(
                owner,
                "contains",
                &relative_path(&context.repo, path),
                "missing-target",
                None,
            );
        }
        return;
    };
    let file_id = stable_id("rust", "file", &source.relative);
    context.facts.add_edge(owner, &file_id, "contains", None);
    let root = source.syntax.root();
    if root.has_error() {
        context.facts.add_unresolved(
            &file_id,
            "contains",
            "Rust syntax could not be fully parsed",
            "unsupported-form",
            span_value(root.span(), &source.relative),
        );
    }
    active.insert(path.to_owned());
    items::process_items(
        context,
        root,
        &file_id,
        module,
        &ModuleScope::for_file(&source, crate_context, directory_is_parent),
        active,
    );
    active.remove(path);
}
