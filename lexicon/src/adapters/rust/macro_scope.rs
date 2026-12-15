use super::ast::Ast;
use super::flow::Analyzer;
use super::model::ValueSet;
use super::{call_resolution, imports, resolve};
use std::collections::BTreeMap;

// A macro block owns just the names it introduces. Branches can borrow the
// outer bindings without copying the function's full data-flow environment.
#[derive(Default)]
pub(super) struct MacroScope<'a> {
    outer: Option<&'a MacroScope<'a>>,
    values: BTreeMap<String, ValueSet>,
    prefixes: BTreeMap<String, String>,
    pub(super) incomplete: bool,
}

impl<'a> MacroScope<'a> {
    pub(super) fn child(outer: &'a Self) -> Self {
        Self {
            outer: Some(outer),
            ..Self::default()
        }
    }

    pub(super) fn bind(&mut self, analyzer: &mut Analyzer<'_>, pattern: Ast<'_>, value: &ValueSet) {
        let outer = std::mem::take(&mut analyzer.env);
        analyzer.bind_pattern(pattern, value);
        self.values
            .extend(std::mem::replace(&mut analyzer.env, outer));
    }

    fn scopes<'s>(
        &'s self,
        analyzer: &'s Analyzer<'_>,
    ) -> impl Iterator<Item = &'s MacroScope<'s>> {
        std::iter::successors(Some(self), |scope| scope.outer)
            .chain(analyzer.macro_imports.iter().rev())
    }

    fn path(&self, analyzer: &Analyzer<'_>, path: &str) -> Option<String> {
        let (first, rest) = path.split_once("::").unwrap_or((path, ""));
        if matches!(first, "crate" | "self" | "super" | "Self") {
            return Some(path.into());
        }
        for scope in self.scopes(analyzer) {
            if !rest.is_empty()
                && let Some(prefix) = scope.prefixes.get(first)
            {
                return (!prefix.is_empty()).then(|| format!("{prefix}::{rest}"));
            }
            if scope.incomplete {
                return None;
            }
        }
        Some(path.into())
    }

    pub(super) fn value(&self, analyzer: &mut Analyzer<'_>, path: Ast<'_>) -> ValueSet {
        let path = path.field("function").unwrap_or(path);
        let mut found = None;
        if path.kind() == "identifier" {
            let name = path.text();
            let mut local = Some(self);
            while let Some(scope) = local {
                if let Some(binding) = scope.values.get(name) {
                    found = Some(binding);
                    break;
                }
                if scope.incomplete {
                    return ValueSet::default();
                }
                local = scope.outer;
            }
            if found.is_none() {
                found = analyzer.env.get(name);
            }
            if found.is_none() {
                for scope in analyzer.macro_imports.iter().rev() {
                    if let Some(binding) = scope.values.get(name) {
                        found = Some(binding);
                        break;
                    }
                    if scope.incomplete {
                        return ValueSet::default();
                    }
                }
            }
        }
        let resolved;
        let value = match found {
            Some(value) => value,
            None => {
                let Some(text) = self.path(analyzer, &path.normalized()) else {
                    return ValueSet::default();
                };
                resolved =
                    call_resolution::function_item(analyzer.context, analyzer.function, &text);
                &resolved
            }
        };
        // Charge candidates before copying inherited sets or queuing edges.
        let left = analyzer
            .macro_targets_left
            .and_then(|n| n.checked_sub(value.callables.len().max(1)));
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

    pub(super) fn items(&mut self, analyzer: &Analyzer<'_>, block: Ast<'_>) {
        let mut names = Vec::new();
        for item in block.children() {
            if item.kind() == "use_declaration" {
                let (aliases, wildcard) = imports::local_aliases(item);
                self.incomplete |= wildcard;
                names.extend(aliases);
                continue;
            }
            let Some(name) = item.field("name") else {
                continue;
            };
            let kind = item.kind();
            if matches!(
                kind,
                "mod_item" | "struct_item" | "enum_item" | "type_item" | "trait_item"
            ) {
                self.prefixes.insert(name.text().into(), String::new());
            }
            if matches!(kind, "function_item" | "const_item" | "static_item")
                || (kind == "struct_item"
                    && !item
                        .field("body")
                        .is_some_and(|body| body.kind() == "field_declaration_list"))
            {
                self.values.insert(name.text().into(), ValueSet::default());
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
        let aliases: BTreeMap<_, _> = names
            .iter()
            .filter(|(name, path)| {
                // A function imported as m from m::f cannot itself supply m::.
                if path.split("::").next() == Some(name.as_str()) {
                    return false;
                }
                let targets = resolve::resolve_qns(context, path, analyzer.function);
                targets.is_empty() || targets.iter().any(|qn| is_prefix(qn))
            })
            .map(|(name, path)| (name.as_str(), path.as_str()))
            .collect();
        for (name, path) in &names {
            if name == "_" {
                continue;
            }
            let Some(path) = self.import_path(analyzer, path, &aliases) else {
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
        path: &str,
        aliases: &BTreeMap<&str, &str>,
    ) -> Option<String> {
        let mut path = path.to_owned();
        for _ in 0..64 {
            if let Some((first, rest)) = path.split_once("::")
                && let Some(prefix) = aliases.get(first)
            {
                path = format!("{prefix}::{rest}");
                continue;
            }
            return self.path(analyzer, &path);
        }
        None
    }
}
