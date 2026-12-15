use crate::adapters::rust::model::{Context, FunctionInfo, OpaqueImport};
pub(crate) use crate::adapters::rust::type_resolution::{
    is_builtin_path, is_external_path, value_from_type,
};
use std::collections::{BTreeSet, HashMap, HashSet};

pub(crate) fn resolve_type_ids(
    context: &Context,
    path: &str,
    function: &FunctionInfo,
) -> BTreeSet<String> {
    resolve_qns(context, path, function)
        .into_iter()
        .filter_map(|qn| context.types.get(&qn).cloned())
        .collect()
}

pub(crate) fn resolve_trait_ids(
    context: &Context,
    path: &str,
    function: &FunctionInfo,
) -> BTreeSet<String> {
    resolve_qns(context, path, function)
        .into_iter()
        .filter_map(|qn| context.traits.get(&qn).cloned())
        .collect()
}

pub(crate) fn resolve_qns(
    context: &Context,
    raw: &str,
    function: &FunctionInfo,
) -> BTreeSet<String> {
    resolve_in_scope(
        context,
        raw,
        &function.module_qn,
        &function.crate_qn,
        function.self_type.as_deref(),
        false,
    )
}

pub(crate) fn resolve_value_qns(
    context: &Context,
    raw: &str,
    module_qn: &str,
    crate_qn: &str,
    self_type: Option<&str>,
) -> BTreeSet<String> {
    resolve_in_scope(context, raw, module_qn, crate_qn, self_type, true)
}

fn resolve_in_scope(
    context: &Context,
    raw: &str,
    module_qn: &str,
    crate_qn: &str,
    self_type: Option<&str>,
    values_only: bool,
) -> BTreeSet<String> {
    let path = clean_path(raw);
    if path.is_empty() {
        return BTreeSet::new();
    }
    if path == "Self" {
        return self_type
            .filter(|value| *value != "Self")
            .map(|value| resolve_in_scope(context, value, module_qn, crate_qn, None, false))
            .unwrap_or_default();
    }
    if let Some(rest) = path.strip_prefix("Self::") {
        let mut result = BTreeSet::new();
        if let Some(self_type) = self_type.filter(|value| *value != "Self") {
            for qn in resolve_in_scope(context, self_type, module_qn, crate_qn, None, false) {
                result.extend(existing(
                    context,
                    module_qn,
                    values_only,
                    [format!("{qn}::{rest}")],
                ));
            }
        }
        return result;
    }
    if let Some(rest) = path.strip_prefix("crate::") {
        return existing(
            context,
            module_qn,
            values_only,
            [format!("{}::{rest}", crate_qn)],
        );
    }
    if let Some(rest) = path.strip_prefix("self::") {
        return existing(
            context,
            module_qn,
            values_only,
            [format!("{}::{rest}", module_qn)],
        );
    }
    if path.starts_with("super::") {
        let mut base = module_qn;
        let mut rest = path.as_str();
        while let Some(next) = rest.strip_prefix("super::") {
            base = base
                .rsplit_once("::")
                .map(|(value, _)| value)
                .unwrap_or(crate_qn);
            rest = next;
        }
        return existing(context, module_qn, values_only, [format!("{base}::{rest}")]);
    }
    let (first, suffix) = path
        .split_once("::")
        .map(|(a, b)| (a, Some(b)))
        .unwrap_or((&path, None));
    if let Some(scope) = context.imports.get(module_qn)
        && let Some(entries) = scope.bindings.get(first)
    {
        let targets = binding_targets(entries, module_qn, values_only && suffix.is_none());
        let imported = existing(
            context,
            module_qn,
            values_only,
            targets.map(|target| {
                suffix
                    .map(|rest| format!("{target}::{rest}"))
                    .unwrap_or_else(|| target.clone())
            }),
        );
        if !imported.is_empty() {
            return imported;
        }
    }
    let direct_local = format!("{module_qn}::{path}");
    if has_qn(context, &direct_local)
        || (suffix.is_some()
            && context
                .modules
                .contains_key(&format!("{module_qn}::{first}")))
    {
        let reexported = existing(context, module_qn, values_only, [direct_local]);
        if !reexported.is_empty() {
            return reexported;
        }
    }
    if let Some(scope) = context.imports.get(module_qn)
        && let Some(imports) = scope.opaque.get(first)
    {
        if suffix.is_none()
            && imports
                .iter()
                .all(|(kind, _)| *kind == OpaqueImport::BuiltinType)
        {
            return existing(
                context,
                module_qn,
                values_only,
                scope
                    .glob_modules
                    .iter()
                    .map(|(module, _)| format!("{module}::{path}")),
            )
            .into_iter()
            .filter(|qn| has_value(context, qn) && value_visible(context, qn, module_qn))
            .collect();
        }
        return BTreeSet::new();
    }
    // Imports from unindexed modules may supply the name. A bare-name
    // heuristic cannot establish a definite call into an unrelated module.
    let unindexed_glob = suffix.is_none()
        && context
            .imports
            .get(module_qn)
            .is_some_and(|scope| scope.has_unindexed_glob);
    let mut base = module_qn;
    while !unindexed_glob && base != crate_qn {
        let Some((parent, _)) = base.rsplit_once("::") else {
            break;
        };
        base = parent;
        let ancestor = existing(context, module_qn, values_only, [format!("{base}::{path}")]);
        if !ancestor.is_empty() {
            return ancestor;
        }
    }
    if let Some(scope) = context.imports.get(module_qn) {
        let globbed = existing(
            context,
            module_qn,
            values_only,
            scope
                .glob_modules
                .iter()
                .map(|(module, _)| format!("{module}::{path}")),
        );
        if !globbed.is_empty() {
            return globbed
                .into_iter()
                .filter(|qn| {
                    value_visible(context, qn, module_qn)
                        || (!values_only
                            && (has_type(context, qn) || context.macros.contains_key(qn)))
                })
                .collect();
        }
    }
    if let Some(libraries) = context
        .crate_by_qn(crate_qn)
        .and_then(|item| item.local_crates.get(first))
    {
        return existing(
            context,
            module_qn,
            values_only,
            libraries.iter().map(|library| {
                suffix
                    .map(|rest| format!("{library}::{rest}"))
                    .unwrap_or_else(|| library.clone())
            }),
        );
    }
    if suffix.is_none() {
        if unindexed_glob
            || is_prelude_builtin(&path)
            || (values_only
                && context
                    .imports
                    .get(module_qn)
                    .is_some_and(|scope| scope.bindings.contains_key(first)))
        {
            return BTreeSet::new();
        }
        let Some(by_crate) = context.short_names.get(&path) else {
            return BTreeSet::new();
        };
        let mut result = BTreeSet::new();
        if let Some(visible) = context.visible_crates.get(crate_qn) {
            for owner_crate in visible {
                if let Some(qns) = by_crate.get(owner_crate) {
                    result.extend(qns.iter().cloned());
                }
            }
        } else {
            for qns in by_crate.values() {
                result.extend(qns.iter().cloned());
            }
        }
        return result;
    }
    BTreeSet::new()
}

fn is_prelude_builtin(name: &str) -> bool {
    matches!(
        name,
        "Some"
            | "None"
            | "Ok"
            | "Err"
            | "drop"
            | "size_of"
            | "align_of"
            | "String"
            | "Vec"
            | "Option"
            | "Result"
            | "Box"
            | "AsMut"
            | "AsRef"
            | "Clone"
            | "Copy"
            | "Default"
            | "Drop"
            | "Eq"
            | "Extend"
            | "Fn"
            | "FnMut"
            | "FnOnce"
            | "From"
            | "FromIterator"
            | "Into"
            | "IntoIterator"
            | "Iterator"
            | "Ord"
            | "PartialEq"
            | "PartialOrd"
            | "Send"
            | "Sized"
            | "Sync"
            | "ToOwned"
            | "ToString"
            | "TryFrom"
            | "TryInto"
            | "Unpin"
            | "bool"
            | "char"
            | "str"
            | "usize"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "f32"
            | "f64"
    )
}

fn owner_crate_qn<'a>(qn: &'a str, crate_qns: &HashSet<&str>) -> &'a str {
    let mut candidate = qn;
    while !crate_qns.contains(candidate) {
        let Some((parent, _)) = candidate.rsplit_once("::") else {
            return qn;
        };
        candidate = parent;
    }
    candidate
}

pub(crate) fn index_symbols(context: &mut Context) {
    let crate_qns: HashSet<&str> = context.crates.iter().map(|item| item.qn.as_str()).collect();
    let mut short_names: HashMap<String, HashMap<String, Vec<String>>> = HashMap::new();
    for qn in context
        .modules
        .keys()
        .chain(context.symbols.keys())
        .chain(context.types.keys())
        .chain(context.traits.keys())
        .chain(context.macros.keys())
        .chain(context.constructors.keys())
        .chain(context.type_aliases.keys())
        .chain(context.value_types.keys())
    {
        if let Some((_, name)) = qn.rsplit_once("::") {
            let owner = owner_crate_qn(qn, &crate_qns);
            let list = short_names
                .entry(name.to_owned())
                .or_default()
                .entry(owner.to_owned())
                .or_default();
            list.push(qn.clone());
        }
    }
    for by_crate in short_names.values_mut() {
        for qns in by_crate.values_mut() {
            qns.sort();
            qns.dedup();
        }
    }
    context.short_names = short_names;

    let mut package_libraries: HashMap<&std::path::Path, Vec<&str>> = HashMap::new();
    for item in &context.crates {
        if item.is_library {
            package_libraries
                .entry(item.package_root.as_path())
                .or_default()
                .push(item.qn.as_str());
        }
    }
    let mut visible_crates = HashMap::with_capacity(context.crates.len());
    for item in &context.crates {
        let mut visible = HashSet::new();
        visible.insert(item.qn.clone());
        if let Some(libraries) = package_libraries.get(item.package_root.as_path()) {
            visible.extend(libraries.iter().map(|&qn| qn.to_owned()));
        }
        visible_crates.entry(item.qn.clone()).or_insert(visible);
    }
    context.visible_crates = visible_crates;
}

fn existing(
    context: &Context,
    importing: &str,
    values_only: bool,
    candidates: impl IntoIterator<Item = String>,
) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    for candidate in candidates {
        if has_qn(context, &candidate) {
            result.insert(candidate.clone());
        }
        result.extend(expand_module_reexport(context, &candidate, importing, values_only).0);
    }
    result
}

// Constructors and constants have no function body to inspect.
pub(crate) fn value_visible(context: &Context, qn: &str, importing: &str) -> bool {
    if let Some(scope) = context.value_visibility.get(qn) {
        return visible_from(scope, importing);
    }
    let Some(function) = context
        .symbols
        .get(qn)
        .and_then(|id| context.functions.get(id))
    else {
        return true;
    };
    let Some(item) = function.body.node().parent() else {
        return false;
    };
    visible_from(
        &visibility_scope(item, &function.module_qn, &function.crate_qn),
        importing,
    )
}

fn binding_targets<'a>(
    entries: &'a [crate::adapters::rust::model::ImportBinding],
    importing: &'a str,
    values_only: bool,
) -> impl Iterator<Item = &'a String> {
    entries
        .iter()
        .filter(move |entry| visible_from(&entry.visibility, importing))
        .flat_map(move |entry| {
            if values_only {
                &entry.values
            } else {
                &entry.names
            }
        })
}

fn visible_from(prefix: &str, importing: &str) -> bool {
    prefix.is_empty()
        || importing == prefix
        || importing
            .strip_prefix(prefix)
            .is_some_and(|suffix| suffix.starts_with("::"))
}

// Both a declaration and each use along its path restrict visibility.
pub(crate) fn visibility_scope(
    item: super::ast::Ast<'_>,
    module_qn: &str,
    crate_qn: &str,
) -> String {
    let modifier = item
        .children()
        .find(|node| node.kind() == "visibility_modifier");
    modifier_scope(modifier, module_qn, crate_qn)
}

pub(crate) fn modifier_scope(
    modifier: Option<super::ast::Ast<'_>>,
    module_qn: &str,
    crate_qn: &str,
) -> String {
    let visibility = modifier.map(|node| node.normalized()).unwrap_or_default();
    if visibility == "pub" {
        return String::new();
    }
    let scope = visibility
        .strip_prefix("pub(")
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or("self");
    let scope = scope.strip_prefix("in").unwrap_or(scope);
    let mut base = module_qn;
    let mut parts = scope.split("::").peekable();
    if parts.peek() == Some(&"crate") {
        base = crate_qn;
        parts.next();
    } else if parts.peek() == Some(&"self") {
        parts.next();
    } else {
        while parts.peek() == Some(&"super") {
            base = base
                .rsplit_once("::")
                .map_or(crate_qn, |(parent, _)| parent);
            parts.next();
        }
    }
    if parts.peek().is_none() {
        return base.to_owned();
    }
    format!("{base}::{}", parts.collect::<Vec<_>>().join("::"))
}

// Named imports need the same visible glob paths as qualified lookups,
// including bindings for which there is no indexed symbol.
pub(crate) fn expand_module_reexport(
    context: &Context,
    candidate: &str,
    importing: &str,
    values_only: bool,
) -> (BTreeSet<String>, BTreeSet<OpaqueImport>) {
    let mut result = BTreeSet::new();
    let mut opaque = BTreeSet::new();
    let mut pending = vec![(candidate.to_owned(), importing.to_owned())];
    let mut visited = BTreeSet::new();
    while let Some((path, importer)) = pending.pop() {
        if !visited.insert((path.clone(), importer.clone())) {
            continue;
        }
        // The deepest local module owns the prefix. An outer glob cannot
        // supply a different module with the same name.
        let Some(current) = path
            .rmatch_indices("::")
            .map(|(i, _)| &path[..i])
            .find(|module| context.modules.contains_key(*module))
        else {
            continue;
        };
        let Some(scope) = context.imports.get(current) else {
            continue;
        };
        let rest = &path[current.len() + 2..];
        let (first, suffix) = rest
            .split_once("::")
            .map(|(a, b)| (a, Some(b)))
            .unwrap_or((rest, None));
        // An explicit type can coexist with a local or named value.
        if suffix.is_none()
            && let Some(entries) = scope.opaque.get(first)
        {
            opaque.extend(
                entries
                    .iter()
                    .filter(|(_, visibility)| visible_from(visibility, &importer))
                    .map(|(kind, _)| *kind),
            );
        }
        if values_only && suffix.is_none() && has_value(context, &path) {
            continue;
        }
        if let Some(entries) = scope.bindings.get(first) {
            let mut found = false;
            for target in binding_targets(entries, &importer, values_only && suffix.is_none()) {
                let qn = suffix
                    .map(|tail| format!("{target}::{tail}"))
                    .unwrap_or_else(|| target.clone());
                if has_qn(context, &qn) && (!values_only || value_visible(context, &qn, &importer))
                {
                    result.insert(qn);
                    found = true;
                }
            }
            if found || (values_only && entries.iter().any(|entry| !entry.values.is_empty())) {
                continue;
            }
        }
        // A private explicit import still shadows its module's glob. Visibility
        // governs forwarding the alias itself, not whether the glob survives.
        if scope.opaque.get(first).is_some_and(|entries| {
            entries
                .iter()
                .any(|(kind, _)| suffix.is_some() || *kind != OpaqueImport::BuiltinType)
        }) {
            continue;
        }
        // A binding must be visible to the caller and every intervening glob.
        // The deepest common ancestor captures all those constraints.
        let mut shared = current;
        while !visible_from(shared, &importer) {
            shared = shared.rsplit_once("::").map_or("", |(parent, _)| parent);
        }
        for (target, visibility) in &scope.glob_modules {
            if !visible_from(visibility, &importer) {
                continue;
            }
            let qn = format!("{target}::{rest}");
            // Visibility of a value does not govern a type or macro
            // with the same qualified name.
            let visible = (has_value(context, &qn)
                && !has_value(context, candidate)
                && value_visible(context, &qn, shared))
                || (!values_only
                    && ((has_type(context, &qn) && !has_type(context, candidate))
                        || (context.macros.contains_key(&qn)
                            && !context.macros.contains_key(candidate))));
            if visible {
                result.insert(qn);
            } else if !has_qn(context, &qn)
                || (values_only && !has_value(context, &qn) && !has_value(context, candidate))
            {
                pending.push((qn, shared.to_owned()));
            }
        }
    }
    (result, opaque)
}

pub(crate) fn resolve_any_qns(
    context: &Context,
    path: &str,
    module_qn: &str,
    crate_qn: &str,
) -> BTreeSet<String> {
    resolve_in_scope(context, path, module_qn, crate_qn, None, false)
}

pub(crate) fn clean_path(raw: &str) -> String {
    let mut output = String::new();
    let mut depth = 0usize;
    for ch in raw.trim().trim_start_matches("::").chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 && !ch.is_whitespace() => output.push(ch),
            _ => {}
        }
    }
    output
}

fn has_type(context: &Context, qn: &str) -> bool {
    context.modules.contains_key(qn)
        || context.types.contains_key(qn)
        || context.traits.contains_key(qn)
        || context.type_aliases.contains_key(qn)
}

pub(crate) fn has_value(context: &Context, qn: &str) -> bool {
    context.constructors.contains_key(qn)
        || context.value_types.contains_key(qn)
        || context
            .symbols
            .get(qn)
            .is_some_and(|id| context.functions.contains_key(id))
}

fn has_qn(context: &Context, qn: &str) -> bool {
    context.modules.contains_key(qn)
        || context.symbols.contains_key(qn)
        || context.types.contains_key(qn)
        || context.traits.contains_key(qn)
        || context.macros.contains_key(qn)
        || context.constructors.contains_key(qn)
        || context.type_aliases.contains_key(qn)
        || context.value_types.contains_key(qn)
}
