use super::ast::Ast;
use super::flow::Analyzer;
use super::model::ValueSet;
use super::{call_resolution, expr_calls, expr_values, resolve};

pub(crate) fn statement_macro(
    analyzer: &mut Analyzer<'_>,
    statement: Ast<'_>,
    invocation: Ast<'_>,
) {
    if analyzer.record_calls
        && let Some(path) = invocation.field("macro")
    {
        let name = path.normalized();
        let resolution = call_resolution::macro_call(analyzer.context, analyzer.function, &name);
        expr_calls::record(analyzer, statement, resolution);
        expr_values::scan_macro_token_tree(analyzer, invocation, &name, 0, &mut Default::default());
    }
}

pub(crate) fn evaluate(analyzer: &mut Analyzer<'_>, expression: Ast<'_>) -> ValueSet {
    match expression.kind() {
        "identifier" | "scoped_identifier" | "generic_function" | "self" => {
            expr_calls::path_value(analyzer, expression)
        }
        "call_expression" => expr_calls::call(analyzer, expression),
        "closure_expression" => expr_calls::closure_value(analyzer, expression),
        "block" => analyzer.eval_block(expression),
        "async_block" | "unsafe_block" | "const_block" | "gen_block" => {
            analyzer.eval_optional(expression.children().find(|child| child.kind() == "block"))
        }
        "parenthesized_expression" | "try_expression" | "await_expression" | "unary_expression" => {
            analyzer.eval_optional(expression.children().next())
        }
        "reference_expression" => analyzer.eval_optional(expression.field("value")),
        "type_cast_expression" => {
            let value = analyzer.eval_optional(expression.field("value"));
            let Some(ty) = expression.field("type") else {
                return ValueSet::default();
            };
            let mut cast =
                resolve::value_from_type(analyzer.context, &ty.spaced(), analyzer.function);
            if ty.kind() == "function_type" && !value.callables.is_empty() {
                cast.callables = value.callables;
                cast.dynamic_callable = value.dynamic_callable;
            }
            cast
        }
        "struct_expression" => expr_values::structure(analyzer, expression),
        "field_expression" => expr_values::field(analyzer, expression),
        "assignment_expression" => expr_values::assignment(analyzer, expression),
        "return_expression" => {
            let result = analyzer.eval_optional(expression.children().next());
            analyzer.result.return_value.merge(&result);
            result
        }
        "if_expression" => expr_values::conditional(analyzer, expression),
        "match_expression" => expr_values::match_expr(analyzer, expression),
        "loop_expression" => analyzer.eval_optional(expression.field("body")),
        "while_expression" | "for_expression" => {
            let mark = analyzer.scope_mark();
            if expression.kind() == "while_expression" {
                analyzer.eval_optional(expression.field("condition"));
            } else {
                let iter = analyzer.eval_optional(expression.field("value"));
                if let Some(pattern) = expression.field("pattern") {
                    analyzer
                        .declare_pattern(pattern, iter.contained_values.first().unwrap_or(&iter));
                }
            }
            let result = analyzer.eval_optional(expression.field("body"));
            analyzer.restore_scope(mark);
            result
        }
        "macro_invocation" => expr_values::macro_call(analyzer, expression),
        "binary_expression" | "compound_assignment_expr" => {
            let mut result = analyzer.eval_optional(expression.field("left"));
            result.merge(&analyzer.eval_optional(expression.field("right")));
            if expression.field("operator").is_some_and(|operator| {
                matches!(
                    operator.kind(),
                    "==" | "<" | "<=" | "!=" | ">=" | ">" | "&&" | "||"
                )
            }) {
                return builtin();
            }
            result
        }
        "index_expression" => {
            let mut parts = expression.children();
            let base_expr = parts.next();
            let index_expr = parts.next();
            let const_index = index_expr.and_then(parse_usize_literal);
            if let (Some(base_node), Some(index)) = (base_expr, const_index)
                && let Some(unwrapped) = unwrap_shared_ref(base_node)
            {
                if unwrapped.kind() == "array_expression" && unwrapped.field("length").is_none() {
                    let (merged, elements) =
                        expr_values::array_elements(analyzer, unwrapped.children());
                    analyzer.eval_optional(index_expr);
                    if let Some(element) = elements.and_then(|items| items.into_iter().nth(index)) {
                        return element;
                    }
                    return index_fallback(&merged);
                }
                if unwrapped.kind() == "identifier"
                    && let Some(element) = analyzer
                        .local_arrays
                        .get(unwrapped.text())
                        .and_then(|items| items.get(index))
                        .cloned()
                {
                    analyzer.eval_optional(index_expr);
                    return element;
                }
            }
            let base = analyzer.eval_optional(base_expr);
            analyzer.eval_optional(index_expr);
            index_fallback(&base)
        }
        "array_expression" => {
            if let Some(length) = expression.field("length") {
                let item = analyzer.eval_optional(expression.children().next());
                analyzer.eval_expr(length);
                ValueSet {
                    contained_types: item.types.union(&item.contained_types).cloned().collect(),
                    contained_values: vec![item],
                    ..builtin()
                }
            } else {
                expr_values::contained(analyzer, expression.children())
            }
        }
        "tuple_expression" => expr_values::tuple(analyzer, expression.children()),
        "let_condition" => {
            let item = analyzer.eval_optional(expression.field("value"));
            if let Some(pattern) = expression.field("pattern") {
                analyzer.declare_pattern(pattern, &item);
            }
            builtin()
        }
        "let_chain" | "range_expression" => {
            for child in expression.children() {
                analyzer.eval_expr(child);
            }
            builtin()
        }
        "break_expression" | "yield_expression" => {
            analyzer.eval_optional(expression.children().find(|child| child.kind() != "label"))
        }
        "unit_expression" | "continue_expression" | "_" => builtin(),
        kind if kind.ends_with("_literal") => builtin(),
        _ => ValueSet {
            unknown: true,
            ..ValueSet::default()
        },
    }
}

fn index_fallback(base: &ValueSet) -> ValueSet {
    base.contained_values
        .first()
        .cloned()
        .unwrap_or_else(|| ValueSet {
            types: base.contained_types.clone(),
            builtin: base.builtin,
            external: base.external,
            unknown: base.contained_types.is_empty() && !base.builtin && !base.external,
            ..ValueSet::default()
        })
}

pub(crate) fn unwrap_shared_ref(mut node: Ast<'_>) -> Option<Ast<'_>> {
    loop {
        match node.kind() {
            "parenthesized_expression" => node = node.children().next()?,
            "reference_expression" => {
                if node
                    .children()
                    .any(|child| child.kind() == "mutable_specifier")
                {
                    return None;
                }
                node = node.field("value")?;
            }
            _ => return Some(node),
        }
    }
}

fn parse_usize_literal(node: Ast<'_>) -> Option<usize> {
    if node.kind() != "integer_literal" {
        return None;
    }
    let text = node.text();
    let digits = text.strip_suffix("usize").unwrap_or(text);
    let cleaned: String = digits.chars().filter(|&ch| ch != '_').collect();
    if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16).ok()
    } else if let Some(oct) = cleaned
        .strip_prefix("0o")
        .or_else(|| cleaned.strip_prefix("0O"))
    {
        usize::from_str_radix(oct, 8).ok()
    } else if let Some(bin) = cleaned
        .strip_prefix("0b")
        .or_else(|| cleaned.strip_prefix("0B"))
    {
        usize::from_str_radix(bin, 2).ok()
    } else {
        cleaned.parse().ok()
    }
}

fn builtin() -> ValueSet {
    ValueSet {
        builtin: true,
        ..ValueSet::default()
    }
}
