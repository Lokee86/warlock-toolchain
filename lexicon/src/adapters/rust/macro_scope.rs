use super::ast::Ast;
use super::flow::Analyzer;
use super::model::ValueSet;
use super::{call_resolution, imports, resolve};
use std::collections::{BTreeMap, BTreeSet};

// A macro block owns just the names it introduces. Branches can borrow the
// outer bindings without copying the function's full data-flow environment.
#[derive(Default)]
pub(super) struct MacroScope<'a> {
    outer: Option<&'a MacroScope<'a>>,
    values: BTreeMap<String, ValueSet>,
    prefixes: BTreeMap<String, String>,
    mark: usize,
    conditional_imports: BTreeSet<String>,
    incomplete: bool,
}

impl<'a> MacroScope<'a> {
    pub(super) fn incomplete(&self) -> bool {
        self.incomplete || !self.conditional_imports.is_empty()
    }

    fn blocks(&self, name: &str) -> bool {
        self.incomplete || self.conditional_imports.contains(name)
    }

    pub(super) fn child(outer: &'a Self) -> Self {
        Self {
            outer: Some(outer),
            ..Self::default()
        }
    }

    pub(super) fn bind(
        &mut self,
        analyzer: &mut Analyzer<'_>,
        pattern: Ast<'_>,
        value: &ValueSet,
        depth: usize,
    ) {
        if !super::expr_values::within_macro_depth(pattern, depth) {
            // An unvisited pattern may shadow any of the previous bindings.
            self.values.clear();
            self.incomplete = true;
            super::expr_values::incomplete_macro(analyzer, pattern);
            return;
        }
        let outer = std::mem::take(&mut analyzer.env);
        analyzer.bind_pattern(pattern, value);
        for (name, binding) in std::mem::replace(&mut analyzer.env, outer) {
            self.values
                .insert(name.trim_start_matches("r#").to_owned(), binding);
        }
    }

    fn scopes<'s>(
        &'s self,
        analyzer: &'s Analyzer<'_>,
    ) -> impl Iterator<Item = &'s MacroScope<'s>> {
        std::iter::successors(Some(self), |scope| scope.outer)
            .chain(analyzer.macro_imports.iter().rev())
    }

    // Resolve the path itself, before an ordinary call infers its return.
    // This lookup must not consume or depend on the macro walker's budget.
    pub(super) fn imported_callable(analyzer: &Analyzer<'_>, source: Ast<'_>) -> Option<ValueSet> {
        if analyzer.macro_imports.is_empty() {
            return None;
        }
        let blocked = || {
            Some(ValueSet {
                dynamic_callable: true,
                ..ValueSet::default()
            })
        };
        let source = source.field("function").unwrap_or(source);
        match source.kind() {
            "identifier" => {
                let name = source.text().trim_start_matches("r#");
                for scope in analyzer.macro_imports.iter().rev() {
                    if analyzer.declared_since(scope.mark, name) {
                        return None;
                    }
                    if let Some(value) = scope.values.get(name) {
                        // Leave opaque and non-callable items to ordinary type inference.
                        return (!value.callables.is_empty()).then(|| value.clone());
                    }
                    if scope.blocks(name) {
                        return blocked();
                    }
                }
                None
            }
            "scoped_identifier" => {
                let path = source.normalized();
                let (first, rest) = path.split_once("::")?;
                let key = first.trim_start_matches("r#");
                if matches!(first, "" | "crate" | "self" | "super" | "Self") {
                    return None;
                }
                for scope in analyzer.macro_imports.iter().rev() {
                    if let Some(prefix) = scope.prefixes.get(key) {
                        if prefix.is_empty() {
                            return None;
                        }
                        let target = indexed_path(analyzer, format!("{prefix}::{rest}"));
                        let value = call_resolution::function_item(
                            analyzer.context,
                            analyzer.function,
                            &target,
                        );
                        return (!value.callables.is_empty()).then_some(value);
                    }
                    // A conditional alias may hide both a parent import and
                    // an identically named module. Prevent path_call retrying it.
                    if scope.blocks(key) {
                        return blocked();
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn path(&self, analyzer: &Analyzer<'_>, path: &str) -> Option<String> {
        if path.starts_with("::") {
            // Absolute imports start at the extern prelude in modern Rust.
            return None;
        }
        let (first, rest) = path.split_once("::").unwrap_or((path, ""));
        if matches!(first, "crate" | "self" | "super" | "Self") {
            return Some(indexed_path(analyzer, path.into()));
        }
        for scope in self.scopes(analyzer) {
            if !rest.is_empty()
                && let Some(prefix) = scope.prefixes.get(first.trim_start_matches("r#"))
            {
                return (!prefix.is_empty())
                    .then(|| indexed_path(analyzer, format!("{prefix}::{rest}")));
            }
            if scope.blocks(first.trim_start_matches("r#")) {
                return None;
            }
        }
        Some(indexed_path(analyzer, path.into()))
    }

    pub(super) fn value(&self, analyzer: &mut Analyzer<'_>, path: Ast<'_>) -> ValueSet {
        let path = path.field("function").unwrap_or(path);
        let mut found = None;
        if path.kind() == "identifier" {
            let name = path.text().trim_start_matches("r#");
            let mut local = Some(self);
            while let Some(scope) = local {
                if let Some(binding) = scope.values.get(name) {
                    found = Some(binding);
                    break;
                }
                if scope.blocks(name) {
                    return ValueSet::default();
                }
                local = scope.outer;
            }
            if found.is_none() {
                // A let shadows an item from its own or an enclosing block.
                // An inner item shadows a let from a previous block.
                found = analyzer.macro_binding(name);
                for scope in analyzer.macro_imports.iter().rev() {
                    let binding = scope.values.get(name);
                    if binding.is_none() && !scope.blocks(name) {
                        continue;
                    }
                    if analyzer.declared_since(scope.mark, name) {
                        break;
                    }
                    let Some(binding) = binding else {
                        return ValueSet::default();
                    };
                    found = Some(binding);
                    break;
                }
            }
        }
        let mut cost = 1;
        let resolved;
        let value = match found {
            Some(value) => value,
            None => {
                let Some(text) = self.path(analyzer, &path.normalized()) else {
                    return ValueSet::default();
                };
                let remaining = analyzer.macro_targets_left.unwrap_or_default();
                cost = lookup_cost(analyzer.context, &text, remaining);
                if cost > remaining {
                    analyzer.macro_targets_left = None;
                    super::expr_values::incomplete_macro(analyzer, path);
                    return ValueSet::default();
                }
                resolved =
                    call_resolution::function_item(analyzer.context, analyzer.function, &text);
                &resolved
            }
        };
        // Charge candidates before copying inherited sets or queuing edges.
        let left = analyzer
            .macro_targets_left
            .and_then(|n| n.checked_sub(value.callables.len().max(cost)));
        if left.is_none() {
            analyzer.macro_targets_left = None;
            super::expr_values::incomplete_macro(analyzer, path);
            return ValueSet::default();
        }
        let result = ValueSet {
            callables: value.callables.clone(),
            dynamic_callable: value.dynamic_callable,
            ..ValueSet::default()
        };
        analyzer.macro_targets_left = left;
        result
    }

    pub(super) fn items(&mut self, analyzer: &mut Analyzer<'_>, block: Ast<'_>, depth: usize) {
        self.mark = analyzer.scope_mark();
        let mut names = Vec::new();
        for (item, conditional) in super::expr_values::active_statements(block) {
            if conditional && item.kind().ends_with("_item") {
                self.incomplete = true;
                continue;
            }
            if item.kind() == "use_declaration" {
                if !super::expr_values::within_macro_depth(item, depth) {
                    self.incomplete = true;
                    continue;
                }
                let (aliases, wildcard) = imports::local_aliases(item);
                self.incomplete |= wildcard;
                if conditional {
                    self.conditional_imports
                        .extend(aliases.into_iter().map(|(name, _)| name));
                } else {
                    names.extend(aliases);
                }
                continue;
            }
            let Some(name) = item.field("name") else {
                continue;
            };
            let name = name.text().trim_start_matches("r#");
            let kind = item.kind();
            if matches!(
                kind,
                "mod_item" | "struct_item" | "enum_item" | "type_item" | "trait_item"
            ) {
                self.prefixes.insert(name.into(), String::new());
            }
            if matches!(kind, "function_item" | "const_item" | "static_item")
                || (kind == "struct_item"
                    && !item
                        .field("body")
                        .is_some_and(|body| body.kind() == "field_declaration_list"))
            {
                self.values.insert(name.into(), ValueSet::default());
            }
        }

        // Rust imports are visible throughout a block, including earlier use
        // declarations. Resolve the local prefix before trying the module.
        let context = analyzer.context;
        let is_prefix = |qn: &str| {
            context.modules.contains_key(qn)
                || context.types.contains_key(qn)
                || context.type_aliases.contains_key(qn)
                || context.traits.contains_key(qn)
        };
        // Only imports inside reparsed tokens share the macro budget.
        // Ordinary block imports must resolve identically during inference.
        let budget = if self.outer.is_some() {
            &mut analyzer.macro_targets_left
        } else {
            &mut analyzer.import_targets_left
        };
        for (_, path) in &names {
            *budget = budget.and_then(|n| n.checked_sub(lookup_cost(context, path, n)));
            if budget.is_none() {
                self.incomplete = true;
                *budget = Some(0);
                return;
            }
        }
        let bare: BTreeMap<_, _> = names
            .iter()
            .map(|(name, path)| (name.as_str(), path.as_str()))
            .collect();
        let aliases: BTreeMap<_, _> = names
            .iter()
            .filter(|(_, path)| {
                let targets = resolve::resolve_qns(context, path, analyzer.function);
                targets.is_empty() || targets.iter().any(|qn| is_prefix(qn))
            })
            .map(|(name, path)| (name.as_str(), path.as_str()))
            .collect();
        // Resolve every alias against the same enclosing scope. Installing
        // one earlier must not rewrite a later prefix a second time.
        let paths: Vec<_> = names
            .iter()
            .map(|(name, path)| self.import_path(analyzer, name, path, &aliases, &bare))
            .collect();
        for ((name, _), path) in names.iter().zip(paths) {
            if name == "_" {
                continue;
            }
            let Some(path) = path else {
                self.incomplete = true;
                continue;
            };
            let qns = resolve::resolve_qns(context, &path, analyzer.function);
            let value = call_resolution::function_item(context, analyzer.function, &path);
            let prefix = qns.iter().any(|qn| is_prefix(qn));
            if !value.callables.is_empty()
                || qns.iter().any(|qn| context.value_types.contains_key(qn))
            {
                self.values.insert(name.clone(), value);
            } else if qns.is_empty() {
                if path.split("::").next() == Some(name.as_str()) {
                    self.incomplete = true;
                }
                self.values.entry(name.clone()).or_default();
                self.prefixes.entry(name.clone()).or_default();
            }
            if prefix {
                self.prefixes.insert(name.clone(), path);
            }
        }
    }

    fn import_path(
        &self,
        analyzer: &Analyzer<'_>,
        name: &str,
        path: &str,
        aliases: &BTreeMap<&str, &str>,
        bare: &BTreeMap<&str, &str>,
    ) -> Option<String> {
        let mut path = path.to_owned();
        let mut defining = name;
        for _ in 0..64 {
            let (first, rest) = path.split_once("::").unwrap_or((&path, ""));
            let first = first.trim_start_matches("r#");
            // A bare use can rename another function alias. A qualified
            // path must start in the type namespace.
            let sources = if rest.is_empty() { bare } else { aliases };
            if first == defining {
                return self.path(analyzer, &path);
            }
            let Some((alias, prefix)) = sources.get_key_value(first) else {
                return self.path(analyzer, &path);
            };
            defining = alias;
            path = if rest.is_empty() {
                (*prefix).to_owned()
            } else {
                format!("{prefix}::{rest}")
            };
        }
        None
    }
}

// Keep the spelling of raw declarations (e.g. r#type), but allow raw
// references to a declaration indexed with its plain spelling.
fn indexed_path(analyzer: &Analyzer<'_>, path: String) -> String {
    if path.contains("r#")
        && resolve::resolve_qns(analyzer.context, &path, analyzer.function).is_empty()
    {
        path.replace("r#", "")
    } else {
        path
    }
}

// Bound the short-name fallback before it allocates candidate strings.
// Qualified paths do not use this index.
fn lookup_cost(context: &super::model::Context, path: &str, remaining: usize) -> usize {
    let Some(groups) = context.short_names.get(path) else {
        return 1;
    };
    let mut total = 0;
    for entries in groups.values() {
        total += entries.len();
        if total > remaining {
            break;
        }
    }
    total.max(1)
}
