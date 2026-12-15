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
        scan_macro_token_tree(analyzer, expression, &name);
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
    for child in invocation.children() {
        if child.kind() == "token_tree" {
            walk_macro_tokens(analyzer, child);
        }
    }
}

fn walk_macro_tokens(analyzer: &mut Analyzer<'_>, tree: Ast<'_>) {
    let tokens: Vec<Ast<'_>> = tree.tokens().collect();
    let mut i = 0usize;
    while i < tokens.len() {
        let token = tokens[i];
        if token.kind() == "token_tree" {
            walk_macro_tokens(analyzer, token);
            i += 1;
            continue;
        }
        let prev_is_dot = i > 0 && tokens[i - 1].kind() == ".";
        if !prev_is_dot
            && matches!(
                token.kind(),
                "identifier" | "crate" | "super" | "self"
            )
        {
            let mut path = token.text().to_owned();
            let mut end = i + 1;
            while end + 1 < tokens.len()
                && tokens[end].kind() == "::"
                && tokens[end + 1].kind() == "identifier"
            {
                path.push_str("::");
                path.push_str(tokens[end + 1].text());
                end += 2;
            }
            if end < tokens.len()
                && tokens[end].kind() == "token_tree"
                && tokens[end].text().starts_with('(')
            {
                let value = call_resolution::function_item(
                    analyzer.context,
                    analyzer.function,
                    &path,
                );
                if !value.callables.is_empty() {
                    let possible = value.callables.len() > 1;
                    let resolution = super::call_model::CallResolution {
                        possible,
                        targets: value.callables,
                        ..super::call_model::CallResolution::default()
                    };
                    record(analyzer, token, resolution);
                }
                walk_macro_tokens(analyzer, tokens[end]);
                i = end + 1;
                continue;
            }
            i = end;
            continue;
        }
        i += 1;
    }
}
