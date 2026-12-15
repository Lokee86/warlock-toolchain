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

    fn path(&self, path: &str) -> Option<String> {
        let (first, rest) = path.split_once("::").unwrap_or((path, ""));
        if matches!(first, "crate" | "self" | "super" | "Self") {
            return Some(path.into());
        }
        if !rest.is_empty()
            && let Some(prefix) = self.prefixes.get(first)
        {
            return (!prefix.is_empty()).then(|| format!("{prefix}::{rest}"));
        }
        if self.incomplete {
            return None;
        }
        match self.outer {
            Some(outer) => outer.path(path),
            None => Some(path.into()),
        }
    }

    pub(super) fn value(&self, analyzer: &Analyzer<'_>, path: Ast<'_>) -> ValueSet {
        let path = path.field("function").unwrap_or(path);
        if path.kind() == "identifier" {
            let mut scope = Some(self);
            while let Some(current) = scope {
                if let Some(found) = current.values.get(path.text()) {
                    return found.clone();
                }
                if current.incomplete {
                    return ValueSet::default();
                }
                scope = current.outer;
            }
            if let Some(found) = analyzer.env.get(path.text()) {
                return ValueSet {
                    callables: found.callables.clone(),
                    ..Default::default()
                };
            }
        }
        self.path(&path.normalized())
            .map(|text| call_resolution::function_item(analyzer.context, analyzer.function, &text))
            .unwrap_or_default()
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
        let aliases: BTreeMap<_, _> = names
            .iter()
            .map(|(name, path)| (name.as_str(), path.as_str()))
            .collect();
        for (name, path) in &names {
            if name == "_" {
                continue;
            }
            let Some(path) = self.import_path(path, &aliases) else {
                self.incomplete = true;
                continue;
            };
            let context = analyzer.context;
            let qns = resolve::resolve_qns(context, &path, analyzer.function);
            let value = call_resolution::function_item(context, analyzer.function, &path);
            let prefix = qns.iter().any(|qn| {
                context.modules.contains_key(qn)
                    || context.types.contains_key(qn)
                    || context.type_aliases.contains_key(qn)
                    || context.traits.contains_key(qn)
            });
            if !value.callables.is_empty()
                || qns.iter().any(|qn| context.value_types.contains_key(qn))
            {
                self.values.insert(name.clone(), value);
            } else if qns.is_empty() {
                self.values.entry(name.clone()).or_default();
                self.prefixes.entry(name.clone()).or_default();
            }
            if prefix {
                self.prefixes.insert(name.clone(), path);
            }
        }
    }

    fn import_path(&self, path: &str, aliases: &BTreeMap<&str, &str>) -> Option<String> {
        let mut path = path.to_owned();
        for _ in 0..64 {
            if let Some((first, rest)) = path.split_once("::")
                && let Some(prefix) = aliases.get(first)
            {
                path = format!("{prefix}::{rest}");
                continue;
            }
            return match self.outer {
                Some(outer) => outer.path(&path),
                None => Some(path),
            };
        }
        None
    }
}
