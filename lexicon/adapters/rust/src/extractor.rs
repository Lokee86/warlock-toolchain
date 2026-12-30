use crate::contract::stable_id;
use crate::model::Context;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) fn extract(context: &mut Context) {
    let crates = context.crates.clone();
    for crate_context in &crates {
        if context.sources.contains_key(&crate_context.root) {
            process_file(
                context,
                &crate_context.root,
                &crate_context.node_id,
                &crate_context.qn,
                crate_context,
            );
        }
    }
    let remaining: Vec<PathBuf> = context
        .sources
        .keys()
        .filter(|path| !context.processed.iter().any(|(seen, _)| seen == *path))
        .cloned()
        .collect();
    let owners = fallback_owners(&crates);
    for path in remaining {
        if let Some(crate_context) = fallback_owner(&path, &owners) {
            process_file(
                context,
                &path,
                &crate_context.node_id,
                &crate_context.qn,
                crate_context,
            );
        } else {
            context.facts.add_unresolved(
                &stable_id("rust", "repository", &context.repository),
                "contains",
                &path.display().to_string(),
                "unsupported-form",
                None,
            );
        }
    }
    crate::relationships::finalize(context);
}

fn fallback_owners(
    crates: &[crate::model::CrateContext],
) -> HashMap<PathBuf, &crate::model::CrateContext> {
    let mut owners = HashMap::<PathBuf, &crate::model::CrateContext>::new();
    for candidate in crates {
        let root = PathBuf::from(crate::paths::filesystem_path(&candidate.package_root));
        owners
            .entry(root)
            .and_modify(|owner| {
                if (&candidate.fallback_rank, &candidate.qn, &candidate.root)
                    < (&owner.fallback_rank, &owner.qn, &owner.root)
                {
                    *owner = candidate;
                }
            })
            .or_insert(candidate);
    }
    owners
}

fn fallback_owner<'a>(
    path: &Path,
    owners: &HashMap<PathBuf, &'a crate::model::CrateContext>,
) -> Option<&'a crate::model::CrateContext> {
    let path = PathBuf::from(crate::paths::filesystem_path(path));
    path.ancestors().find_map(|dir| owners.get(dir).copied())
}

pub(crate) fn process_file(
    context: &mut Context,
    path: &Path,
    owner: &str,
    module: &str,
    crate_context: &crate::model::CrateContext,
) {
    if !context
        .processed
        .insert((path.to_path_buf(), module.to_string()))
    {
        return;
    }
    let Some(source) = context.sources.get(path).cloned() else {
        context.facts.add_unresolved(
            owner,
            "contains",
            &path.display().to_string(),
            "missing-target",
            None,
        );
        return;
    };
    let file_id = stable_id("rust", "file", &source.relative);
    context
        .module_files
        .entry(module.to_string())
        .or_insert_with(|| file_id.clone());
    context.facts.add_edge(owner, &file_id, "contains", None);
    let items = source.syntax.items.clone();
    crate::items::process_items(context, &items, &file_id, module, &source, crate_context);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CrateContext;

    fn target(package: &str, qn: &str, root: &str, rank: u8) -> CrateContext {
        CrateContext {
            qn: qn.into(),
            node_id: String::new(),
            root: root.into(),
            package_root: package.into(),
            fallback_rank: rank,
            external_crates: Default::default(),
        }
    }

    #[test]
    fn fallback_prefers_deepest_package_then_library_binary_and_name() {
        let targets = vec![
            target("workspace", "pkg::zzz_test", "workspace/tests/test.rs", 2),
            target("workspace", "pkg::z_bin", "workspace/src/main.rs", 1),
            target("workspace", "pkg::lib", "workspace/src/lib.rs", 0),
            target(
                "workspace/nested",
                "nested::test",
                "workspace/nested/tests/test.rs",
                2,
            ),
        ];
        assert_eq!(
            fallback_owner(
                Path::new("workspace/src/orphan.rs"),
                &fallback_owners(&targets)
            )
            .unwrap()
            .qn,
            "pkg::lib"
        );
        assert_eq!(
            fallback_owner(
                Path::new("workspace/nested/src/orphan.rs"),
                &fallback_owners(&targets)
            )
            .unwrap()
            .qn,
            "nested::test"
        );
        assert_eq!(
            fallback_owner(
                Path::new("workspace/src/orphan.rs"),
                &fallback_owners(&targets[..2])
            )
            .unwrap()
            .qn,
            "pkg::z_bin"
        );
        assert!(
            fallback_owner(Path::new("elsewhere/orphan.rs"), &fallback_owners(&targets)).is_none()
        );
        let ties = vec![
            target("workspace", "pkg::z", "workspace/z.rs", 2),
            target("workspace", "pkg::a", "workspace/a.rs", 2),
        ];
        assert_eq!(
            fallback_owner(Path::new("workspace/orphan.rs"), &fallback_owners(&ties))
                .unwrap()
                .qn,
            "pkg::a"
        );
        let same_names = vec![
            target("workspace", "pkg::x", "workspace/z.rs", 2),
            target("workspace", "pkg::x", "workspace/a.rs", 2),
        ];
        assert_eq!(
            fallback_owner(
                Path::new("workspace/orphan.rs"),
                &fallback_owners(&same_names)
            )
            .unwrap()
            .root,
            Path::new("workspace/a.rs")
        );
    }
}
