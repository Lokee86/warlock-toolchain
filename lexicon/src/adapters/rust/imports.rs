use super::ast::{Ast, NodeRef};
use super::declarations::{item_expression, item_span};
use crate::adapters::rust::dependencies::dependency_attributes;
use crate::adapters::rust::model::{Context, ImportBinding, OpaqueImport, PendingImport};
use crate::adapters::rust::paths::{span_start, span_value};
use crate::adapters::rust::resolve;

struct Binding {
    path: String,
    alias: Option<String>,
    glob: bool,
}

pub(crate) fn record(
    context: &mut Context,
    item: Ast<'_>,
    owner: &str,
    module: &str,
    crate_qn: &str,
    source: &crate::adapters::rust::model::SourceFile,
) {
    let Some(argument) = item.field("argument") else {
        return;
    };
    let span = item_span(item);
    let expression = item_expression(item);
    let start = span_start(span);
    let path = argument.normalized();
    let qn = format!(
        "{module}::use:{}@{}:{}",
        path.trim_start_matches("::"),
        start.0,
        start.1
    );
    let id = context.facts.add_node(
        "rust",
        "import",
        &qn,
        &expression,
        &source.relative,
        &qn,
        None,
        span_value(span, &source.relative),
        Default::default(),
    );
    crate::adapters::rust::relationships::define_and_contain(
        context,
        owner,
        &id,
        span,
        &source.relative,
    );
    context.pending_imports.push(PendingImport {
        owner_id: owner.into(),
        module_qn: module.into(),
        crate_qn: crate_qn.into(),
        source_file_id: crate::adapters::rust::contract::stable_id(
            "rust",
            "file",
            &source.relative,
        ),
        item: NodeRef::new(&source.syntax, argument),
        visibility: resolve::visibility_scope(item, module, crate_qn),
        expression,
        span: span_value(span, &source.relative),
    });
}

pub(crate) fn resolve_all(context: &mut Context) {
    let pending = std::mem::take(&mut context.pending_imports);
    let scans: Vec<_> = pending
        .iter()
        .map(|item| {
            let mut bindings = Vec::new();
            flatten(item.item.node(), "", &mut bindings);
            bindings
        })
        .collect();
    for _ in 0..4 {
        let mut changed = false;
        for (item, bindings) in pending.iter().zip(&scans) {
            for binding in bindings {
                changed |= install(context, item, binding, false);
            }
        }
        if !changed {
            break;
        }
    }
    for (item, bindings) in pending.iter().zip(scans) {
        for binding in bindings {
            install(context, item, &binding, true);
        }
    }
}

fn install(context: &mut Context, item: &PendingImport, binding: &Binding, emit: bool) -> bool {
    let builtin = builtin_root(&binding.path);
    let external = !builtin && external_root(context, &binding.path, &item.crate_qn);
    if builtin || external {
        if binding.glob {
            let scope = context.imports.entry(item.module_qn.clone()).or_default();
            let changed = !scope.has_unindexed_glob;
            scope.has_unindexed_glob = true;
            return changed;
        }
        let alias = binding
            .alias
            .clone()
            .unwrap_or_else(|| binding.path.split("::").last().unwrap_or_default().into());
        if alias == "_" {
            return false;
        }
        let scope = context.imports.entry(item.module_qn.clone()).or_default();
        // A tuple variant, a constructor and a type may all be capitalized.
        // Only allow a globbed value alongside a known type-only import.
        let kind = if external {
            OpaqueImport::External
        } else if binding.path.trim_start_matches("::") == "std::process::Command" {
            OpaqueImport::BuiltinType
        } else {
            OpaqueImport::Builtin
        };
        return scope
            .opaque
            .entry(alias)
            .or_default()
            .insert((kind, item.visibility.clone()));
    }
    let targets = resolve::resolve_any_qns(context, &binding.path, &item.module_qn, &item.crate_qn);
    // A single use may forward both an indexed type and an opaque value.
    let mut changed = false;
    if !binding.glob
        && let Some((parent_path, item_name)) = binding.path.rsplit_once("::")
    {
        let parent_modules =
            resolve::resolve_any_qns(context, parent_path, &item.module_qn, &item.crate_qn);
        let forwarded: Vec<_> = parent_modules
            .iter()
            .flat_map(|parent| {
                resolve::expand_module_reexport(
                    context,
                    &format!("{parent}::{item_name}"),
                    &item.module_qn,
                    true,
                )
                .1
            })
            .map(|kind| (kind, item.visibility.clone()))
            .collect();
        if !forwarded.is_empty() {
            let alias = binding.alias.clone().unwrap_or_else(|| item_name.into());
            if alias == "_" {
                return false;
            }
            let scope = context.imports.entry(item.module_qn.clone()).or_default();
            // Only this use path was provisional. An independent import may
            // supply the same alias in another namespace.
            if targets.is_empty()
                && let Some(entries) = scope.bindings.get_mut(&alias)
            {
                let before = entries.len();
                entries.retain(|entry| entry.path != binding.path);
                changed |= entries.len() != before;
            }
            let imports = scope.opaque.entry(alias).or_default();
            for entry in forwarded {
                changed |= imports.insert(entry);
            }
            if targets.is_empty() {
                return changed;
            }
        }
    }
    if binding.glob {
        for target in &targets {
            if context.modules.contains_key(target) {
                changed |= context
                    .imports
                    .entry(item.module_qn.clone())
                    .or_default()
                    .glob_modules
                    .insert((target.clone(), item.visibility.clone()));
            }
        }
    } else {
        let alias = binding
            .alias
            .clone()
            .unwrap_or_else(|| binding.path.split("::").last().unwrap_or_default().into());
        // An alias can carry a type without carrying the identically named
        // private function. Preserve the namespaces across named re-exports.
        let mut values = resolve::resolve_value_qns(
            context,
            &binding.path,
            &item.module_qn,
            &item.crate_qn,
            None,
        );
        values.retain(|qn| {
            targets.contains(qn)
                && resolve::has_value(context, qn)
                && resolve::value_visible(context, qn, &item.module_qn)
        });
        let scope = context.imports.entry(item.module_qn.clone()).or_default();
        let entries = scope.bindings.entry(alias).or_default();
        let entry = ImportBinding {
            path: binding.path.clone(),
            visibility: item.visibility.clone(),
            names: targets.clone(),
            values,
        };
        if let Some(old) = entries
            .iter_mut()
            .find(|old| old.path == entry.path && old.visibility == entry.visibility)
        {
            changed |= old != &entry;
            *old = entry;
        } else if !entry.names.is_empty() {
            entries.push(entry);
            changed = true;
        }
    }
    if emit {
        if targets.is_empty() {
            context.facts.add_unresolved(
                &item.owner_id,
                "imports",
                &item.expression,
                if binding.path.starts_with("crate::")
                    || binding.path.starts_with("self::")
                    || binding.path.starts_with("super::")
                {
                    "dynamic-target"
                } else {
                    "external-target"
                },
                item.span.clone(),
            );
        } else {
            for qn in targets {
                if let Some(id) = any_id(context, &qn) {
                    context
                        .facts
                        .add_edge(&item.owner_id, &id, "imports", item.span.clone());
                    if let Some(target_module) = context.modules.get(&qn) {
                        let target_implementation =
                            context.module_files.get(&qn).unwrap_or(target_module);
                        // An import of an inline module declared in the same
                        // file is not a file-level dependency.
                        if target_implementation != &item.source_file_id {
                            context.facts.add_edge_with_attributes(
                                &item.source_file_id,
                                target_implementation,
                                "depends-on",
                                item.span.clone(),
                                dependency_attributes("local", &item.expression, "", false, true),
                            );
                        }
                    }
                }
            }
        }
    }
    changed
}

/// Block-local aliases are not installed in the surrounding module.
/// A wildcard cannot be enumerated safely by the macro argument pass.
pub(super) fn local_aliases(item: Ast<'_>) -> (Vec<(String, String)>, bool) {
    let mut entries = Vec::new();
    let Some(argument) = item.field("argument") else {
        return (Vec::new(), true);
    };
    flatten(argument, "", &mut entries);
    let wildcard = entries.iter().any(|entry| entry.glob);
    let aliases = entries
        .into_iter()
        .filter(|entry| !entry.glob)
        .map(|entry| {
            let name = entry
                .alias
                .unwrap_or_else(|| entry.path.rsplit("::").next().unwrap_or_default().into());
            (name.trim_start_matches("r#").to_owned(), entry.path)
        })
        .collect();
    (aliases, wildcard)
}

fn flatten(tree: Ast<'_>, prefix: &str, output: &mut Vec<Binding>) {
    match tree.kind() {
        "scoped_use_list" => {
            if let Some(list) = tree.field("list") {
                let prefix = tree.field("path").map_or_else(
                    || prefix.to_owned(),
                    |path| join_path(prefix, &path.normalized()),
                );
                flatten(list, &prefix, output);
            }
        }
        "use_list" => {
            for item in tree.children() {
                flatten(item, prefix, output);
            }
        }
        "use_as_clause" => {
            if let (Some(path), Some(alias)) = (tree.field("path"), tree.field("alias")) {
                output.push(Binding {
                    path: join_path(prefix, &path.normalized()),
                    alias: Some(alias.text().into()),
                    glob: false,
                });
            }
        }
        "use_wildcard" => output.push(Binding {
            path: tree.children().next().map_or_else(
                || prefix.to_owned(),
                |path| join_path(prefix, &path.normalized()),
            ),
            alias: None,
            glob: true,
        }),
        "self" => output.push(Binding {
            path: prefix.into(),
            alias: prefix
                .split("::")
                .last()
                .filter(|part| !part.is_empty())
                .map(str::to_owned),
            glob: false,
        }),
        "identifier" | "scoped_identifier" | "crate" | "super" | "metavariable" => {
            output.push(Binding {
                path: join_path(prefix, &tree.normalized()),
                alias: None,
                glob: false,
            })
        }
        _ => {}
    }
}

fn join_path(prefix: &str, path: &str) -> String {
    if prefix.is_empty() {
        path.into()
    } else {
        format!("{prefix}::{}", path.trim_start_matches("::"))
    }
}

fn any_id(context: &Context, qn: &str) -> Option<String> {
    context
        .symbols
        .get(qn)
        .or_else(|| context.modules.get(qn))
        .or_else(|| context.types.get(qn))
        .or_else(|| context.traits.get(qn))
        .or_else(|| context.macros.get(qn))
        .or_else(|| context.constructors.get(qn))
        .cloned()
}

fn builtin_root(path: &str) -> bool {
    matches!(
        path.trim_start_matches("::")
            .split("::")
            .next()
            .unwrap_or_default(),
        "std" | "core" | "alloc" | "proc_macro" | "test"
    )
}

fn external_root(context: &Context, path: &str, crate_qn: &str) -> bool {
    let root = path
        .trim_start_matches("::")
        .split("::")
        .next()
        .unwrap_or_default();
    context
        .crate_by_qn(crate_qn)
        .is_some_and(|item| item.external_crates.contains(root))
}
