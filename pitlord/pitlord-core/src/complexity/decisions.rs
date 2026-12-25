use tree_sitter::Node;

/// Only executable syntax counts. In particular, the same token may appear
/// in types, patterns, macros, comments, strings or regular expressions.
pub(super) fn decisions(node: Node<'_>, source: &str, ext: &str) -> usize {
    match node.kind() {
        "if_statement"
        | "if_expression"
        | "elif_clause"
        | "if_clause"
        | "conditional_expression"
        | "ternary_expression"
        | "conditional"
        | "for_statement"
        | "for_expression"
        | "for_in_statement"
        | "for_range_loop"
        | "for_in_clause"
        | "enhanced_for_statement"
        | "foreach_statement"
        | "while_statement"
        | "while_expression"
        | "do_statement"
        | "do_while_statement"
        | "catch_clause"
        | "catch_block"
        | "except_clause"
        | "except_group_clause"
        | "catch_filter_clause"
        | "when_clause"
        | "guard"
        | "pattern_guard"
        | "if_guard"
        | "unless_guard" => 1,
        // Kotlin uses this name for the try block. Only Rust's postfix ? branches here.
        "try_expression" => usize::from(source[node.byte_range()].ends_with('?')),
        "boolean_operator" | "binary_expression" | "binary" | "binary_operator" => {
            logical_operator(node, source)
        }
        "let_declaration" => usize::from(node.child_by_field_name("alternative").is_some()),
        "let_chain" => {
            let mut cursor = node.walk();
            node.children(&mut cursor)
                .filter(|child| child.kind() == "&&")
                .count()
        }
        "match_pattern" => usize::from(node.child_by_field_name("condition").is_some()),
        // A Rust match is exhaustive. N possible arms add N - 1 paths.
        "match_block" => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .filter(|child| child.kind() == "match_arm")
                .count()
                .saturating_sub(1)
        }
        _ => other_decisions(node, source, ext),
    }
}

fn logical_operator(node: Node<'_>, source: &str) -> usize {
    let op = node
        .child_by_field_name("operator")
        .or_else(|| node.child_by_field_name("op"));
    usize::from(op.is_some_and(|op| matches!(&source[op.byte_range()], "&&" | "||" | "and" | "or")))
}

fn other_decisions(node: Node<'_>, source: &str, ext: &str) -> usize {
    match node.kind() {
        "switch_case" | "expression_case" | "type_case" | "communication_case" | "in_clause"
        | "when" | "rescue" | "rescue_modifier" | "if_modifier" | "unless_modifier"
        | "until_modifier" | "while_modifier" => 1,
        // Ruby keywords have named nodes as well as anonymous keyword tokens.
        "if" | "elsif" | "unless" | "while" | "until" | "for" => 1,
        "case_statement" | "switch_label" | "switch_section" => {
            usize::from(node.child(0).is_some_and(|first| first.kind() == "case"))
        }
        "when_entry" => usize::from(node.child_by_field_name("condition").is_some()),
        "switch_expression_arm" | "pattern_section" => usize::from(
            node.named_child(0)
                .is_some_and(|pattern| &source[pattern.byte_range()] != "_"),
        ),
        "case_clause" => usize::from(!python_catch_all(node, source)),
        _ if ext == "blood" => blood_decisions(node, source),
        _ => 0,
    }
}

/// Blood decision nodes (see `lexicon/tree-sitter-blood/node-types.json`):
/// every `if`/`while`/`for`/`?`/`catch` arm and `let ... else` fallback adds
/// one path, an exhaustive `match` adds arms - 1, and each logical `&&`,
/// `||` or `??` binary operator adds one.
fn blood_decisions(node: Node<'_>, source: &str) -> usize {
    match node.kind() {
        "if_expr" | "while_expr" | "for_expr" | "catch_arm" | "question_expr" => 1,
        "let_statement" => usize::from(node.child_by_field_name("otherwise").is_some()),
        // A Blood match is exhaustive. N possible arms add N - 1 paths.
        "match_expr" => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .filter(|child| child.kind() == "match_arm")
                .count()
                .saturating_sub(1)
        }
        // `binary_expr` carries its operator as an unnamed token between the
        // `left` and `right` fields.
        "binary_expr" => {
            let mut cursor = node.walk();
            usize::from(node.children(&mut cursor).any(|child| {
                !child.is_named() && matches!(&source[child.byte_range()], "&&" | "||" | "??")
            }))
        }
        _ => 0,
    }
}

fn python_catch_all(node: Node<'_>, source: &str) -> bool {
    let Some(pattern) = node.named_child(0) else {
        return false;
    };
    if pattern.kind() != "case_pattern" || pattern.next_sibling().is_some_and(|n| n.kind() == ",") {
        return false;
    }
    let value = &source[pattern.byte_range()];
    value == "_"
        || (pattern
            .named_child(0)
            .is_some_and(|p| p.kind() == "dotted_name" && p.named_child_count() == 1)
            && !matches!(value, "None" | "True" | "False"))
}
