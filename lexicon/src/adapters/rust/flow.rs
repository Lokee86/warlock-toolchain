use super::ast::Ast;
use crate::adapters::rust::call_model::AnalysisResult;
use crate::adapters::rust::model::{Context, FunctionInfo, ValueSet};
use crate::adapters::rust::resolve;
use std::collections::BTreeMap;

struct LocalBinding {
    name: String,
    previous: Option<ValueSet>,
    previous_index: Option<usize>,
    array: Option<Vec<ValueSet>>,
}

pub(crate) struct Analyzer<'a> {
    bindings: Vec<LocalBinding>,
    binding_indices: BTreeMap<String, usize>,
    pub(crate) context: &'a Context,
    pub(crate) function: &'a FunctionInfo,
    pub(crate) env: BTreeMap<String, ValueSet>,
    pub(crate) local_arrays: BTreeMap<String, Vec<ValueSet>>,
    pub(crate) result: AnalysisResult,
    pub(crate) record_calls: bool,
    pub(crate) macro_bytes_left: usize,
    pub(crate) macro_parses_left: usize,
    pub(super) macro_imports: Vec<super::macro_scope::MacroScope<'static>>,
    pub(super) macro_targets_left: Option<usize>,
}

impl<'a> Analyzer<'a> {
    pub(crate) fn new(
        context: &'a Context,
        function: &'a FunctionInfo,
        record_calls: bool,
    ) -> Self {
        let parameter_names: std::collections::BTreeSet<_> = function
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect();
        let mut env = BTreeMap::<String, ValueSet>::new();
        for ((closure_id, name), value) in context
            .propagated_captures
            .range((function.id.clone(), String::new())..)
            .take_while(|((id, _), _)| id == &function.id)
        {
            if closure_id == &function.id && !parameter_names.contains(name.as_str()) {
                env.entry(name.clone()).or_default().merge(value);
            }
        }
        for (index, parameter) in function.parameters.iter().enumerate() {
            let mut value = parameter
                .type_text
                .as_deref()
                .map(|text| resolve::value_from_type(context, text, function))
                .unwrap_or_default();
            if parameter.callable_bound {
                value.dynamic_callable = true;
                value.unknown = true;
            }
            if let Some(propagated) = context
                .propagated_parameters
                .get(&(function.id.clone(), index))
            {
                value.merge(propagated);
            }
            env.insert(parameter.name.clone(), value);
        }
        if let Some(self_type) = &function.self_type {
            let value = resolve::value_from_type(context, self_type, function);
            env.entry("self".into()).or_default().merge(&value);
        }
        let mut result = AnalysisResult::default();
        if let Some(return_type) = &function.return_type {
            result
                .return_value
                .merge(&resolve::value_from_type(context, return_type, function));
        }
        Self {
            bindings: Vec::new(),
            binding_indices: BTreeMap::new(),
            context,
            function,
            env,
            local_arrays: BTreeMap::new(),
            result,
            record_calls,
            macro_bytes_left: 1024 * 1024,
            macro_parses_left: 256,
            macro_imports: Vec::new(),
            macro_targets_left: Some(4096),
        }
    }

    pub(crate) fn run(mut self) -> AnalysisResult {
        let value = self.eval_expr(self.function.body.node());
        self.result.return_value.merge(&value);
        self.result
    }

    pub(crate) fn eval_block(&mut self, block: Ast<'_>) -> ValueSet {
        if !self.record_calls || !block.text().contains('!') {
            return self.eval_block_body(block);
        }
        let mut scope = super::macro_scope::MacroScope::default();
        scope.items(self, block, 0);
        self.macro_imports.push(scope);
        let value = self.eval_block_body(block);
        self.macro_imports.pop();
        value
    }

    fn eval_block_body(&mut self, block: Ast<'_>) -> ValueSet {
        let mut last = ValueSet::default();
        let mark = self.scope_mark();
        for (statement, conditional) in super::expr_values::active_statements(block) {
            match statement.kind() {
                "let_declaration" => {
                    let start = self.scope_mark();
                    // A disabled let may reveal a module function or an import,
                    // neither of which is necessarily present in the value map.
                    let fallback = if conditional
                        && !self.macro_imports.is_empty()
                        && let Some(name) = statement
                            .field("pattern")
                            .filter(|p| p.kind() == "identifier")
                    {
                        Some(super::macro_scope::MacroScope::default().value(self, name))
                    } else {
                        None
                    };
                    self.eval_local(statement);
                    // A conditional shadow leaves the prior binding live on
                    // other builds. Neither array layout is authoritative.
                    if conditional {
                        for binding in &self.bindings[start..] {
                            let value = self.env.entry(binding.name.clone()).or_default();
                            // A block import can hide the saved outer value.
                            // Use the lexical alternative if its targets differ.
                            if let Some(visible) = &fallback
                                && binding
                                    .previous
                                    .as_ref()
                                    .is_none_or(|saved| saved.callables != visible.callables)
                            {
                                value.merge(visible);
                                value.dynamic_callable |= visible.callables.is_empty();
                            } else if let Some(previous) = &binding.previous {
                                value.merge(previous);
                            } else {
                                value.dynamic_callable = true;
                            }
                            self.local_arrays.remove(&binding.name);
                        }
                    }
                }
                "expression_statement" => {
                    if let Some(expression) = statement.children().next() {
                        let has_semicolon = statement.tokens().any(|token| token.kind() == ";");
                        if expression.kind() == "macro_invocation" {
                            super::expr_eval::statement_macro(self, statement, expression);
                        } else {
                            let value = self.eval_expr(expression);
                            if !has_semicolon {
                                last = value;
                            }
                        }
                    }
                }
                "empty_statement" | "label" | "shebang" => {}
                kind if kind.ends_with("_item") || kind.ends_with("_declaration") => {}
                _ => last = self.eval_expr(statement),
            }
        }
        self.restore_scope(mark);
        last
    }

    pub(super) fn macro_binding(&self, name: &str) -> Option<&ValueSet> {
        if let Some(index) = self.binding_indices.get(name) {
            return self.env.get(&self.bindings[*index].name);
        }
        self.env
            .get(name)
            .or_else(|| self.env.get(&format!("r#{name}")))
    }

    pub(super) fn declared_since(&self, mark: usize, name: &str) -> bool {
        self.binding_indices
            .get(name)
            .is_some_and(|index| *index >= mark)
    }

    pub(crate) fn scope_mark(&self) -> usize {
        self.bindings.len()
    }

    pub(crate) fn restore_scope(&mut self, mark: usize) {
        for LocalBinding {
            name,
            previous,
            previous_index,
            array,
        } in self.bindings.drain(mark..).rev()
        {
            if !self.macro_imports.is_empty() {
                let key = name.trim_start_matches("r#");
                if let Some(index) = previous_index {
                    self.binding_indices.insert(key.into(), index);
                } else {
                    self.binding_indices.remove(key);
                }
            }
            self.local_arrays.remove(&name);
            if let Some(array) = array {
                self.local_arrays.insert(name.clone(), array);
            }
            if let Some(previous) = previous {
                self.env.insert(name, previous);
            } else {
                self.env.remove(&name);
            }
        }
    }

    fn declare(&mut self, name: String, value: ValueSet) {
        let previous_index = if !self.macro_imports.is_empty() {
            self.binding_indices
                .insert(name.trim_start_matches("r#").into(), self.bindings.len())
        } else {
            None
        };
        self.bindings.push(LocalBinding {
            previous_index,
            previous: self.env.insert(name.clone(), value),
            array: self.local_arrays.remove(&name),
            name,
        });
    }

    pub(crate) fn declare_pattern(&mut self, pattern: Ast<'_>, value: &ValueSet) {
        // Collect a pattern's own bindings separately from shadowed names.
        let outer = std::mem::take(&mut self.env);
        self.bind_pattern(pattern, value);
        for (name, local) in std::mem::replace(&mut self.env, outer) {
            self.declare(name, local);
        }
    }

    fn eval_local(&mut self, local: Ast<'_>) {
        let pattern = local.field("pattern");
        let value_node = local.field("value");
        let is_mut = local
            .raw_children()
            .any(|child| child.kind() == "mutable_specifier");
        let array_binding = (!is_mut)
            .then_some(pattern)
            .flatten()
            .filter(|node| node.kind() == "identifier")
            .and_then(|_| super::expr_eval::unwrap_shared_ref(value_node?));
        let (mut value, mut tracked) = match array_binding {
            Some(literal)
                if literal.kind() == "array_expression" && literal.field("length").is_none() =>
            {
                super::expr_values::array_elements(self, literal.children())
            }
            Some(source) if source.kind() == "identifier" => {
                let positions = self.local_arrays.get(source.text()).cloned();
                (self.eval_optional(value_node), positions)
            }
            _ => (self.eval_optional(value_node), None),
        };
        if !self.macro_imports.is_empty()
            && let Some(source) = value_node.and_then(super::expr_eval::unwrap_shared_ref)
            // A call initializer already holds its return value. Only a
            // function path can be rebound here, never the call's callee.
            && matches!(source.kind(), "identifier" | "scoped_identifier" | "generic_function")
            && self.macro_imports.iter().any(|scope| scope.affects(source))
        {
            // A stored callback uses the same lexical imports as a direct
            // call in a later macro. Preserve the initializer's type facts.
            let resolved = super::macro_scope::MacroScope::default().value(self, source);
            value.callables = resolved.callables;
            value.dynamic_callable = resolved.dynamic_callable;
        }
        if let Some(ty) = local.field("type") {
            let static_value = resolve::value_from_type(self.context, &ty.spaced(), self.function);
            if let Some(items) = tracked.as_mut()
                && let Some(static_element) = static_value.contained_values.first()
            {
                for item in items.iter_mut() {
                    if item.callables.is_empty() && item.types.is_empty() && item.traits.is_empty()
                    {
                        item.merge(static_element);
                    }
                }
            }
            value.merge(&static_value);
        }
        self.eval_optional(local.field("alternative"));
        if let Some(pattern) = pattern {
            if pattern.kind() == "identifier" {
                let name = pattern.text();
                self.declare(name.to_owned(), value);
                if let Some(elements) = tracked {
                    self.local_arrays.insert(name.to_owned(), elements);
                }
            } else {
                self.declare_pattern(pattern, &value);
            }
        }
    }

    pub(crate) fn bind_pattern(&mut self, pattern: Ast<'_>, value: &ValueSet) {
        match pattern.kind() {
            "identifier" | "shorthand_field_identifier" => {
                self.env
                    .entry(pattern.text().into())
                    .or_default()
                    .merge(value);
            }
            "captured_pattern" | "or_pattern" | "slice_pattern" => {
                for child in pattern.children() {
                    self.bind_pattern(child, value);
                }
            }
            "reference_pattern" | "ref_pattern" | "mut_pattern" | "match_pattern" => {
                if let Some(child) = pattern
                    .children()
                    .find(|child| child.kind() != "mutable_specifier")
                {
                    self.bind_pattern(child, value);
                }
            }
            "tuple_pattern" => {
                let elements = pattern.children().count();
                let values = if value.tuple_elements.len() == elements {
                    Some(value.tuple_elements.as_slice())
                } else if value.contained_values.len() == elements {
                    Some(value.contained_values.as_slice())
                } else {
                    value
                        .contained_values
                        .first()
                        .filter(|inner| inner.tuple_elements.len() == elements)
                        .map(|inner| inner.tuple_elements.as_slice())
                };
                for (index, item) in pattern.children().enumerate() {
                    self.bind_pattern(
                        item,
                        values.and_then(|items| items.get(index)).unwrap_or(value),
                    );
                }
            }
            "tuple_struct_pattern" => {
                let inner = value.contained_values.first().unwrap_or(value);
                let fields = || {
                    pattern
                        .children()
                        .filter(|child| child.field_name() != Some("type"))
                };
                let matches = fields().count() == inner.tuple_elements.len();
                for (index, item) in fields().enumerate() {
                    let item_value = if matches {
                        &inner.tuple_elements[index]
                    } else {
                        inner
                    };
                    self.bind_pattern(item, item_value);
                }
            }
            "struct_pattern" => {
                for field in pattern
                    .children()
                    .filter(|child| child.kind() == "field_pattern")
                {
                    if let Some(pattern) = field.field("pattern").or_else(|| field.field("name")) {
                        self.bind_pattern(pattern, value);
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn assign_name(&mut self, name: &str, value: &ValueSet) {
        self.local_arrays.remove(name);
        self.env.entry(name.into()).or_default().merge(value);
    }

    pub(crate) fn eval_optional(&mut self, expression: Option<Ast<'_>>) -> ValueSet {
        expression
            .map(|expression| self.eval_expr(expression))
            .unwrap_or_default()
    }

    pub(crate) fn eval_expr(&mut self, expression: Ast<'_>) -> ValueSet {
        super::expr_eval::evaluate(self, expression)
    }
}
