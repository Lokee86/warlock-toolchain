use super::ast::Ast;
use super::expr_calls::record;
use super::flow::Analyzer;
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
    analyzer.eval_optional(value.field("condition"));
    let mut result = analyzer.eval_optional(value.field("consequence"));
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
            if let Some(pattern) = arm.field("pattern") {
                analyzer.bind_pattern(pattern, &input);
                analyzer.eval_optional(pattern.field("condition"));
            }
            result.merge(&analyzer.eval_optional(arm.field("value")));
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
        scan_macro_token_tree(analyzer, expression, &name, 0);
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

pub(crate) fn contained<'a>(
    analyzer: &mut Analyzer<'_>,
    values: impl Iterator<Item = Ast<'a>>,
) -> ValueSet {
    let mut result = ValueSet {
        builtin: true,
        ..ValueSet::default()
    };
    for value in values {
        let item = analyzer.eval_expr(value);
        result.contained_types.extend(item.types.iter().cloned());
        result
            .contained_types
            .extend(item.contained_types.iter().cloned());
        result.callables.extend(item.callables.iter().cloned());
        result.dynamic_callable |= item.dynamic_callable;
        result.contained_values.push(item);
    }
    result
}

pub(crate) fn tuple<'a>(
    analyzer: &mut Analyzer<'_>,
    values: impl Iterator<Item = Ast<'a>>,
) -> ValueSet {
    let tuple_elements: Vec<_> = values.map(|value| analyzer.eval_expr(value)).collect();
    let mut result = ValueSet {
        tuple_elements: tuple_elements.clone(),
        contained_values: tuple_elements,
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
    if bytes > analyzer.macro_bytes_left || analyzer.macro_parses_left == 0 {
        incomplete_macro(analyzer, tokens);
        return;
    }
    analyzer.macro_bytes_left -= bytes;
    analyzer.macro_parses_left -= 1;
    // Parse the delimited arguments in place, preserving their source spans.
    // Only call expressions count. Tokens in item declarations are not calls.
    if let Ok(parsed) = analyzer.function.body.parse_tokens(tokens)
        && within_macro_depth(parsed.root(), depth)
    {
        walk_macro_expression(analyzer, parsed.root(), depth);
    } else {
        incomplete_macro(analyzer, tokens);
    }
}

// Check the syntax before passing patterns or use lists to recursive helpers.
// Nested token trees receive their own check when parsed as arguments.
fn within_macro_depth(node: Ast<'_>, depth: usize) -> bool {
    depth < 64
        && (node.kind() == "token_tree"
            || node
                .children()
                .all(|child| within_macro_depth(child, depth + 1)))
}

fn incomplete_macro(analyzer: &mut Analyzer<'_>, region: Ast<'_>) {
    analyzer.result.calls.push(super::call_model::CallEvent {
        expression: "macro arguments".into(),
        span: super::paths::span_value(region.span(), &analyzer.function.source_path),
        resolution: super::call_model::CallResolution {
            reason: Some("incomplete-analysis"),
            ..Default::default()
        },
    });
}

// Bind into an empty map so a new local replaces an outer callable of
// the same name instead of merging the two values.
fn bind_macro_pattern(analyzer: &mut Analyzer<'_>, pattern: Ast<'_>, value: &ValueSet) {
    let mut outer = std::mem::take(&mut analyzer.env);
    analyzer.bind_pattern(pattern, value);
    outer.append(&mut analyzer.env);
    analyzer.env = outer;
}

fn walk_macro_expression(analyzer: &mut Analyzer<'_>, node: Ast<'_>, depth: usize) {
    let depth = depth + 1;
    match node.kind() {
        "macro_invocation" => {
            if let Some(path) = node.field("macro") {
                scan_macro_token_tree(analyzer, node, &path.normalized(), depth);
            }
            return;
        }
        // A closure has its own owner. Its body is not a call by the enclosing function.
        "closure_expression" | "token_tree" | "macro_definition" | "attribute_item" => return,
        "let_declaration" | "let_condition" => {
            if let Some(input) = node.field("value") {
                walk_macro_expression(analyzer, input, depth);
            }
            if let Some(otherwise) = node.field("alternative") {
                walk_macro_expression(analyzer, otherwise, depth);
            }
            if let Some(pattern) = node.field("pattern") {
                let value = node
                    .field("value")
                    .filter(|value| {
                        pattern.kind() == "identifier"
                            && matches!(
                                value.kind(),
                                "identifier" | "scoped_identifier" | "generic_function"
                            )
                    })
                    .map(|value| super::expr_calls::path_value(analyzer, value))
                    .unwrap_or_default();
                bind_macro_pattern(analyzer, pattern, &value);
            }
            return;
        }
        "match_arm" | "for_expression" | "if_expression" | "while_expression" => {
            let saved = analyzer.env.clone();
            if node.kind() == "for_expression"
                && let Some(input) = node.field("value")
            {
                walk_macro_expression(analyzer, input, depth);
            }
            if let Some(pattern) = node.field("pattern") {
                bind_macro_pattern(analyzer, pattern, &ValueSet::default());
                if let Some(guard) = pattern.field("condition") {
                    walk_macro_expression(analyzer, guard, depth);
                }
            }
            if let Some(condition) = node.field("condition") {
                walk_macro_expression(analyzer, condition, depth);
            }
            if let Some(body) = node.field(match node.kind() {
                "match_arm" => "value",
                "if_expression" => "consequence",
                _ => "body",
            }) {
                walk_macro_expression(analyzer, body, depth);
            }
            analyzer.env = saved;
            if let Some(otherwise) = node.field("alternative") {
                walk_macro_expression(analyzer, otherwise, depth);
            }
            return;
        }
        kind if kind.ends_with("_item") || kind.ends_with("_pattern") => return,
        "block" => {
            // Block-local definitions shadow names only inside this macro argument.
            let saved = analyzer.env.clone();
            for item in node.children() {
                match item.kind() {
                    "function_item" | "const_item" | "static_item" | "struct_item" => {
                        if let Some(name) = item.field("name") {
                            analyzer.env.insert(name.text().into(), ValueSet::default());
                        }
                    }
                    "use_declaration" => {
                        let Some(aliases) = super::imports::local_aliases(item) else {
                            incomplete_macro(analyzer, node);
                            analyzer.env = saved;
                            return;
                        };
                        for (name, path) in aliases {
                            if name == "_" {
                                continue;
                            }
                            let value = call_resolution::function_item(
                                analyzer.context,
                                analyzer.function,
                                &path,
                            );
                            analyzer.env.insert(name, value);
                        }
                    }
                    _ => {}
                }
            }
            for statement in node.children() {
                walk_macro_expression(analyzer, statement, depth);
            }
            analyzer.env = saved;
            return;
        }
        "call_expression" => {
            if let Some(function) = node.field("function") {
                let path = function.field("function").unwrap_or(function);
                if matches!(path.kind(), "identifier" | "scoped_identifier") {
                    let value = super::expr_calls::path_value(analyzer, path);
                    if !value.callables.is_empty() {
                        let resolution =
                            super::call_support::from_callable_values(analyzer.context, &value);
                        record(analyzer, node, resolution);
                    }
                }
            }
        }
        _ => {}
    }
    for child in node.children() {
        walk_macro_expression(analyzer, child, depth);
    }
}
