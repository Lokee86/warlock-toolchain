use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::contract::stable_id;
use super::items::{self, ModuleScope};
use super::model::{Context, CrateContext};
use super::paths::{relative_path, span_value};

pub(crate) fn extract(
    context: &mut Context,
    unloadable_manifests: &[PathBuf],
    package_roots: &[PathBuf],
) {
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
    let rejected: HashSet<_> = unloadable_manifests
        .iter()
        .filter_map(|manifest| manifest.parent().map(path_key))
        .collect();
    let loaded: HashSet<_> = package_roots.iter().map(|root| path_key(root)).collect();
    let owners: std::collections::HashMap<_, _> = crates
        .iter()
        .map(|krate| (path_key(&krate.package_root), krate))
        .collect();
    let mut excluded = HashSet::new();
    for path in remaining {
        let key = path_key(&path);
        let boundary = key
            .ancestors()
            .find(|dir| rejected.contains(*dir) || loaded.contains(*dir));
        if boundary.is_some_and(|dir| rejected.contains(dir)) {
            excluded.insert(path);
            continue;
        }
        // A package with no analyzable target must not hide a healthy ancestor.
        // Never cross a rejected manifest to find that ancestor.
        if let Some(crate_context) = key
            .ancestors()
            .take_while(|dir| !rejected.contains(*dir))
            .find_map(|dir| owners.get(dir))
        {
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
    // Fallback files can explicitly include a module under a rejected manifest
    // in either traversal order. Prune only after all such references resolve.
    if !excluded.is_empty() {
        for (path, _) in &context.processed {
            excluded.remove(path);
        }
        for path in excluded {
            context.sources.remove(&path);
        }
    }
    crate::adapters::rust::relationships::finalize_structure(context);
}

fn path_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        // Preserve case-only siblings on case-sensitive Windows volumes.
        PathBuf::from(super::paths::filesystem_path(path))
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

#[test]
fn fallback_keys_keep_distinct_package_names() {
    assert_ne!(
        path_key(Path::new("crates/Foo")),
        path_key(Path::new("crates/foo"))
    );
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
