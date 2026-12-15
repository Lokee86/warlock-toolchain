use super::ast::Ast;
use super::expr_calls::record;
use super::flow::Analyzer;
use super::macro_scope::MacroScope;
use super::model::ValueSet;
use super::{call_resolution, resolve};

pub(crate) fn structure(analyzer: &mut Analyzer<'_>, value: Ast<'_>) -> ValueSet {
    if let Some(body) = value.field("body") {
        for field in body.children() {
            let expression = field.field("value").or_else(|| field.children().next());
            analyzer.eval_optional(expression);
        }
    }
    let mut result = ValueSet::default();
    if let Some(path) = value.field("name") {
        let text = path.normalized();
        result.types.extend(resolve::resolve_type_ids(
            analyzer.context,
            &text,
            analyzer.function,
        ));
        if result.types.is_empty() {
            result.builtin = resolve::is_builtin_path(analyzer.context, &text, analyzer.function);
            result.external = !result.builtin
                && resolve::is_external_path(analyzer.context, &text, analyzer.function);
        }
    }
    result.unknown = result.types.is_empty() && !result.builtin && !result.external;
    result
}

pub(crate) fn field(analyzer: &mut Analyzer<'_>, value: Ast<'_>) -> ValueSet {
    let base = analyzer.eval_optional(value.field("value"));
    let Some(member) = value.field("field") else {
        return ValueSet::default();
    };
    let mut result = ValueSet::default();
    if member.kind() == "integer_literal"
        && let Ok(index) = member.text().parse::<usize>()
        && let Some(element) = base.tuple_elements.get(index)
    {
        result.merge(element);
    }
    for type_id in &base.types {
        let Some(qn) = analyzer.context.type_qn_by_id.get(type_id) else {
            continue;
        };
        if let Some(field) = analyzer
            .context
            .fields
            .get(&(qn.clone(), member.text().to_owned()))
        {
            result.merge(&resolve::value_from_type(
                analyzer.context,
                &field.type_text,
                analyzer.function,
            ));
        }
    }
    if result.types.is_empty()
        && result.traits.is_empty()
        && result.callables.is_empty()
        && (base.builtin || base.external)
    {
        result.builtin = base.builtin;
        result.external = base.external;
    }
    result.unknown = result.types.is_empty()
        && result.traits.is_empty()
        && result.callables.is_empty()
        && !result.builtin
        && !result.external;
    result
}

pub(crate) fn assignment(analyzer: &mut Analyzer<'_>, value: Ast<'_>) -> ValueSet {
    let right = analyzer.eval_optional(value.field("right"));
    if let Some(left) = value.field("left") {
        match left.kind() {
            "identifier" | "self" => analyzer.assign_name(left.text(), &right),
            "scoped_identifier" => {}
            _ => {
                analyzer.eval_expr(left);
            }
        }
    }
    right
}

pub(crate) fn conditional(analyzer: &mut Analyzer<'_>, value: Ast<'_>) -> ValueSet {
    let mark = analyzer.scope_mark();
    analyzer.eval_optional(value.field("condition"));
    let mut result = analyzer.eval_optional(value.field("consequence"));
    analyzer.restore_scope(mark);
    if let Some(alternative) = value.field("alternative") {
        result.merge(&analyzer.eval_optional(alternative.children().next()));
    }
    result
}

pub(crate) fn match_expr(analyzer: &mut Analyzer<'_>, value: Ast<'_>) -> ValueSet {
    let input = analyzer.eval_optional(value.field("value"));
    let mut result = ValueSet::default();
    if let Some(body) = value.field("body") {
        for arm in body.children().filter(|child| child.kind() == "match_arm") {
            let mark = analyzer.scope_mark();
            if let Some(pattern) = arm.field("pattern") {
                analyzer.declare_pattern(pattern, &input);
                analyzer.eval_optional(pattern.field("condition"));
            }
            result.merge(&analyzer.eval_optional(arm.field("value")));
            analyzer.restore_scope(mark);
        }
    }
    result
}

pub(crate) fn macro_call(analyzer: &mut Analyzer<'_>, expression: Ast<'_>) -> ValueSet {
    let Some(path) = expression.field("macro") else {
        return ValueSet::default();
    };
    let name = path.normalized();
    if analyzer.record_calls {
        let resolution = call_resolution::macro_call(analyzer.context, analyzer.function, &name);
        record(analyzer, expression, resolution);
        scan_macro_token_tree(analyzer, expression, &name, 0, &mut Default::default());
    }
    ValueSet {
        builtin: matches!(
            name.rsplit("::").next().unwrap_or_default(),
            "concat"
                | "env"
                | "format"
                | "format_args"
                | "include_bytes"
                | "include_str"
                | "stringify"
                | "vec"
                | "write"
                | "writeln"
        ),
        ..ValueSet::default()
    }
}

const MAX_LOCAL_ARRAY_ELEMENTS: usize = 32;

// Source analysis has no selected Cargo feature set. Only the empty
// predicates have a known result independent of the target configuration.
pub(super) fn cfg_enabled(attribute: Ast<'_>) -> Option<bool> {
    if !within_macro_depth(attribute, 0) {
        return None;
    }
    match attribute.normalized().as_str() {
        "#[cfg(any())]" => Some(false),
        "#[cfg(all())]" => Some(true),
        text if text.starts_with("#[cfg") => None,
        _ => Some(true),
    }
}

// Item prepasses and statement evaluation must agree about disabled code.
// The flag marks statements whose configuration is not known to the adapter.
pub(super) fn active_statements(block: Ast<'_>) -> impl Iterator<Item = (Ast<'_>, bool)> {
    let mut enabled = Some(true);
    block.children().filter_map(move |statement| {
        if statement.kind() == "attribute_item" {
            match cfg_enabled(statement) {
                Some(false) => enabled = Some(false),
                None if enabled != Some(false) => enabled = None,
                _ => {}
            }
            return None;
        }
        match enabled.replace(true) {
            Some(false) => None,
            gate => Some((statement, gate.is_none())),
        }
    })
}

pub(crate) fn array_elements<'a>(
    analyzer: &mut Analyzer<'_>,
    values: impl Iterator<Item = Ast<'a>>,
) -> (ValueSet, Option<Vec<ValueSet>>) {
    let mut result = ValueSet {
        builtin: true,
        ..ValueSet::default()
    };
    let mut element: Option<ValueSet> = None;
    let mut tracked = Vec::new();
    let mut positions_known = true;
    let mut excluded = false;
    for value in values {
        if value.kind() == "attribute_item" {
            match cfg_enabled(value) {
                Some(false) => excluded = true,
                None => positions_known = false,
                Some(true) => {}
            }
            continue;
        }
        if std::mem::take(&mut excluded) {
            continue;
        }
        let item = analyzer.eval_expr(value);
        result.contained_types.extend(item.types.iter().cloned());
        result
            .contained_types
            .extend(item.contained_types.iter().cloned());
        result.callables.extend(item.callables.iter().cloned());
        result.dynamic_callable |= item.dynamic_callable;
        element.get_or_insert_with(ValueSet::default).merge(&item);
        if positions_known && tracked.len() < MAX_LOCAL_ARRAY_ELEMENTS {
            tracked.push(item);
        }
    }
    if let Some(element) = element {
        result.contained_values.push(element);
    }
    (result, (!tracked.is_empty()).then_some(tracked))
}

pub(crate) fn contained<'a>(
    analyzer: &mut Analyzer<'_>,
    values: impl Iterator<Item = Ast<'a>>,
) -> ValueSet {
    array_elements(analyzer, values).0
}

pub(crate) fn tuple<'a>(
    analyzer: &mut Analyzer<'_>,
    values: impl Iterator<Item = Ast<'a>>,
) -> ValueSet {
    let tuple_elements: Vec<_> = values.map(|value| analyzer.eval_expr(value)).collect();
    let mut result = ValueSet {
        tuple_elements,
        builtin: true,
        ..ValueSet::default()
    };
    for item in &result.tuple_elements {
        result.contained_types.extend(item.types.iter().cloned());
        result
            .contained_types
            .extend(item.contained_types.iter().cloned());
        result.callables.extend(item.callables.iter().cloned());
        result.dynamic_callable |= item.dynamic_callable;
    }
    result
}

/// Scans a Rust `macro_invocation`'s `token_tree` for path/function calls whose
/// tokens resolve to in-scope functions (e.g. `assert_eq!(helper(), 1)`,
/// `vec![mod_a::build()]`, `format!("{}", compute())`), recursing into nested
/// token trees while skipping non-evaluating macros like `stringify!`.
pub(crate) fn scan_macro_token_tree(
    analyzer: &mut Analyzer<'_>,
    invocation: Ast<'_>,
    macro_name: &str,
    depth: usize,
    scope: &mut MacroScope<'_>,
) {
    let short_name = macro_name.rsplit("::").next().unwrap_or(macro_name);
    if matches!(
        short_name,
        "stringify"
            | "concat"
            | "include_str"
            | "include_bytes"
            | "env"
            | "option_env"
            | "file"
            | "line"
            | "column"
            | "module_path"
            | "cfg"
            | "cfg_attr"
            | "compile_error"
    ) {
        return;
    }
    let Some(tokens) = invocation
        .children()
        .find(|child| child.kind() == "token_tree")
    else {
        return;
    };
    let bytes = tokens.range().len();
    if analyzer.macro_targets_left.is_none()
        || bytes > analyzer.macro_bytes_left
        || analyzer.macro_parses_left == 0
    {
        incomplete_macro(analyzer, tokens);
        return;
    }
    analyzer.macro_bytes_left -= bytes;
    analyzer.macro_parses_left -= 1;
    // Parse the delimited arguments in place, preserving their source spans.
    // Only call expressions count. Tokens in item declarations are not calls.
    if let Ok(parsed) = analyzer.function.body.parse_tokens(tokens) {
        // A short expression without a semicolon can be wrapped in a
        // top-level ERROR marked extra, depending on its byte offset.
        // Unwrap only that full-span wrapper, never arbitrary error nodes.
        let root = parsed.root();
        let arguments = root
            .raw_children()
            .next()
            .filter(|child| child.kind() == "ERROR" && child.range() == tokens.range())
            .unwrap_or(root);
        walk_macro_expression(analyzer, arguments, depth, scope);
    } else {
        incomplete_macro(analyzer, tokens);
    }
}

// Check the syntax before passing patterns or use lists to recursive helpers.
// Nested token trees receive their own check when parsed as arguments.
pub(super) fn within_macro_depth(node: Ast<'_>, depth: usize) -> bool {
    depth < 64
        && node
            .children()
            .all(|child| within_macro_depth(child, depth + 1))
}

pub(super) fn incomplete_macro(analyzer: &mut Analyzer<'_>, region: Ast<'_>) {
    incomplete_region(analyzer, region, "macro arguments");
}

pub(super) fn incomplete_region(analyzer: &mut Analyzer<'_>, region: Ast<'_>, expression: &str) {
    analyzer.result.calls.push(super::call_model::CallEvent {
        expression: expression.into(),
        span: super::paths::span_value(region.span(), &analyzer.function.source_path),
        resolution: super::call_model::CallResolution {
            reason: Some("incomplete-analysis"),
            ..Default::default()
        },
    });
}

fn walk_macro_expression(
    analyzer: &mut Analyzer<'_>,
    node: Ast<'_>,
    depth: usize,
    scope: &mut MacroScope<'_>,
) {
    if depth >= 64 {
        incomplete_macro(analyzer, node);
        return;
    }
    if analyzer.macro_targets_left.is_none() && node.kind() != "macro_invocation" {
        return;
    }
    let depth = depth + 1;
    match node.kind() {
        "macro_invocation" => {
            if let Some(path) = node.field("macro") {
                if within_macro_depth(path, depth) {
                    scan_macro_token_tree(analyzer, node, &path.normalized(), depth, scope);
                } else {
                    incomplete_macro(analyzer, path);
                }
            }
            return;
        }
        // A closure has its own owner. Its body is not a call by the enclosing function.
        "closure_expression" | "token_tree" | "macro_definition" | "attribute_item" => return,
        "let_declaration" | "let_condition" => {
            if let Some(input) = node.field("value") {
                walk_macro_expression(analyzer, input, depth, scope);
            }
            if let Some(otherwise) = node.field("alternative") {
                walk_macro_expression(analyzer, otherwise, depth, scope);
            }
            if let Some(pattern) = node.field("pattern") {
                let value = node
                    .field("value")
                    .filter(|value| {
                        pattern.kind() == "identifier"
                            && within_macro_depth(*value, depth)
                            && !node
                                .raw_children()
                                .any(|part| part.kind() == "mutable_specifier")
                            && matches!(
                                value.kind(),
                                "identifier" | "scoped_identifier" | "generic_function"
                            )
                    })
                    .map(|value| scope.value(analyzer, value))
                    .unwrap_or_default();
                scope.bind(analyzer, pattern, &value, depth);
            }
            return;
        }
        "match_arm" | "for_expression" | "if_expression" | "while_expression" => {
            if node.kind() == "for_expression"
                && let Some(input) = node.field("value")
            {
                walk_macro_expression(analyzer, input, depth, scope);
            }
            let mut local = MacroScope::child(scope);
            if let Some(pattern) = node.field("pattern") {
                local.bind(analyzer, pattern, &ValueSet::default(), depth);
                if let Some(guard) = pattern.field("condition") {
                    walk_macro_expression(analyzer, guard, depth, &mut local);
                }
            }
            if let Some(condition) = node.field("condition") {
                walk_macro_expression(analyzer, condition, depth, &mut local);
            }
            if let Some(body) = node.field(match node.kind() {
                "match_arm" => "value",
                "if_expression" => "consequence",
                _ => "body",
            }) {
                walk_macro_expression(analyzer, body, depth, &mut local);
            }
            if let Some(otherwise) = node.field("alternative") {
                walk_macro_expression(analyzer, otherwise, depth, scope);
            }
            return;
        }
        kind if kind.ends_with("_item") || kind.ends_with("_pattern") => return,
        "block" => {
            let mut local = MacroScope::child(scope);
            local.items(analyzer, node, depth);
            if local.incomplete() {
                incomplete_macro(analyzer, node);
            }
            for (statement, conditional) in active_statements(node) {
                if conditional {
                    incomplete_macro(analyzer, statement);
                    if statement.kind() == "let_declaration"
                        && let Some(pattern) = statement.field("pattern")
                    {
                        local.bind(analyzer, pattern, &ValueSet::default(), depth);
                    }
                    continue;
                }
                walk_macro_expression(analyzer, statement, depth, &mut local);
            }
            return;
        }
        "call_expression" => {
            if let Some(function) = node.field("function") {
                let path = function.field("function").unwrap_or(function);
                if matches!(path.kind(), "identifier" | "scoped_identifier")
                    && within_macro_depth(path, depth)
                {
                    let value = scope.value(analyzer, path);
                    if !value.callables.is_empty() {
                        // Macro evidence does not propagate call results.
                        record(
                            analyzer,
                            node,
                            super::call_model::CallResolution {
                                possible: value.dynamic_callable || value.callables.len() > 1,
                                targets: value.callables,
                                ..Default::default()
                            },
                        );
                    }
                }
            }
        }
        _ => {}
    }
    for child in node.children() {
        walk_macro_expression(analyzer, child, depth, scope);
    }
}
