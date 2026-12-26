use super::{
    declaration_helpers::{declaration_type, declarator_name, internal_linkage},
    model::{ExtractionContext, SourceFile},
    syntax::{first_descendant, last_qualified_part, named_children, node_text, normalize_space},
};
use crate::{DeclarationFacts, ParameterFact};
use tree_sitter::Node;

const STORAGE_MODIFIERS: &[&str] = &[
    "static",
    "extern",
    "inline",
    "virtual",
    "explicit",
    "constexpr",
    "consteval",
    "constinit",
    "friend",
    "register",
    "mutable",
    "thread_local",
];

/// Normalized declaration facts for a `declaration`/`field_declaration`
/// variable, field, constant, or typedef declarator.
pub fn variable(
    node: Node<'_>,
    declarator: Node<'_>,
    context: &ExtractionContext,
    file: &SourceFile,
    source: &[u8],
) -> DeclarationFacts {
    let (declared_type, pointer_depth) = full_declared_type(node, declarator, source);
    DeclarationFacts {
        visibility: Some(declared_visibility(node, context, file, source)),
        declared_type: (!declared_type.is_empty()).then_some(declared_type),
        pointer_depth: (pointer_depth > 0).then_some(pointer_depth),
        modifiers: modifiers(node, declarator, source, false),
        ..DeclarationFacts::default()
    }
}

/// Normalized declaration facts for a function definition or declarator:
/// visibility, return type, ordered parameters, and modifiers.
pub fn callable(
    node: Node<'_>,
    declarator: Node<'_>,
    context: &ExtractionContext,
    file: &SourceFile,
    source: &[u8],
) -> DeclarationFacts {
    let return_type = declaration_type(node, source);
    DeclarationFacts {
        visibility: Some(declared_visibility(node, context, file, source)),
        return_type: (!return_type.is_empty()).then_some(return_type),
        parameters: parameters(declarator, source),
        modifiers: modifiers(node, declarator, source, true),
        ..DeclarationFacts::default()
    }
}

/// Type/namespace-scoped visibility fact (`visibility` only).
pub fn scoped_type(context: &ExtractionContext, file: &SourceFile) -> DeclarationFacts {
    let visibility = if !context.type_id.is_empty() && file.language == "cpp" {
        access_visibility(context)
    } else {
        "public"
    };
    DeclarationFacts {
        visibility: Some(visibility.into()),
        ..DeclarationFacts::default()
    }
}

fn declared_visibility(
    node: Node<'_>,
    context: &ExtractionContext,
    file: &SourceFile,
    source: &[u8],
) -> String {
    if !context.type_id.is_empty() && file.language == "cpp" {
        return access_visibility(context).into();
    }
    if internal_linkage(file, node, context, source) {
        "private".into()
    } else {
        "public".into()
    }
}

fn access_visibility(context: &ExtractionContext) -> &'static str {
    if context.access_specifier == "private" || context.access_specifier == "protected" {
        match context.access_specifier.as_str() {
            "private" => "private",
            _ => "protected",
        }
    } else {
        "public"
    }
}

/// `const`/`volatile`/`restrict`/`_Atomic` qualifiers and storage-class
/// specifiers declared on the node (and, for callables, trailing
/// declarator qualifiers like `void f() const`).
fn modifiers(node: Node<'_>, declarator: Node<'_>, source: &[u8], callable: bool) -> Vec<String> {
    let mut modifiers = Vec::new();
    for child in named_children(node) {
        match child.kind() {
            "type_qualifier" => modifiers.push(node_text(child, source).into()),
            "storage_class_specifier" => {
                let value = node_text(child, source);
                if STORAGE_MODIFIERS.contains(&value) {
                    modifiers.push(value.into());
                }
            }
            _ => {}
        }
    }
    if callable {
        let mut cursor = declarator.walk();
        for child in declarator.children(&mut cursor) {
            if child.kind() == "type_qualifier" {
                modifiers.push(node_text(child, source).into());
            } else if child.kind() == "virtual_specifier" {
                modifiers.push("virtual".into());
            } else if child.kind() == "noexcept" {
                modifiers.push("noexcept".into());
            }
        }
    }
    modifiers
}

/// Full declared type: declaration-level qualifiers + base type + the
/// declarator's pointer/reference suffix (`"const char *"`, `"char **"`,
/// `"const int &"`). Returns the type string and pointer indirection depth.
fn full_declared_type(node: Node<'_>, declarator: Node<'_>, source: &[u8]) -> (String, u32) {
    let mut prefix = String::new();
    for child in named_children(node) {
        if child.kind() == "type_qualifier" {
            prefix.push_str(node_text(child, source));
            prefix.push(' ');
        }
    }
    let base = declaration_type(node, source);
    let mut ops = Vec::new();
    let mut depth = 0u32;
    declarator_ops(declarator, source, &mut ops, &mut depth);
    let suffix = if ops.is_empty() {
        String::new()
    } else {
        format!(" {}", ops.join(""))
    };
    (format!("{prefix}{base}{suffix}"), depth)
}

fn declarator_ops(node: Node<'_>, source: &[u8], ops: &mut Vec<String>, depth: &mut u32) {
    match node.kind() {
        "pointer_declarator" | "abstract_pointer_declarator" => {
            let mut cursor = node.walk();
            let mut op = String::new();
            let mut trailing = String::new();
            for child in node.children(&mut cursor) {
                match child.kind() {
                    "*" => {
                        op.push('*');
                        *depth += 1;
                    }
                    "type_qualifier" => {
                        trailing.push(' ');
                        trailing.push_str(node_text(child, source));
                    }
                    _ => {}
                }
            }
            if !op.is_empty() {
                ops.push(format!("{op}{trailing}"));
            }
        }
        "reference_declarator" | "abstract_reference_declarator" => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if matches!(child.kind(), "&" | "&&") {
                    ops.push(child.kind().into());
                    *depth += 1;
                }
            }
        }
        _ => {}
    }
    if let Some(inner) = node.child_by_field_name("declarator") {
        declarator_ops(inner, source, ops, depth);
    }
}

/// Ordered parameter facts from a `function_declarator`'s parameter list.
fn parameters(declarator: Node<'_>, source: &[u8]) -> Vec<ParameterFact> {
    let Some(list) = first_descendant(declarator, &["parameter_list"]) else {
        return Vec::new();
    };
    named_children(list)
        .into_iter()
        .filter_map(|child| parameter(child, source))
        .collect()
}

fn parameter(node: Node<'_>, source: &[u8]) -> Option<ParameterFact> {
    match node.kind() {
        "parameter_declaration" | "optional_parameter_declaration" => {
            let declarator = node.child_by_field_name("declarator");
            let name = declarator
                .map(|value| last_qualified_part(&declarator_name(value, source)))
                .unwrap_or_default();
            let (declared_type, _) = match declarator {
                Some(value) => full_declared_type(node, value, source),
                None => (declaration_type(node, source), 0),
            };
            let default = node
                .child_by_field_name("default_value")
                .map(|value| normalize_space(node_text(value, source)));
            Some(ParameterFact {
                name,
                declared_type: (!declared_type.is_empty()).then_some(declared_type),
                default: default.clone(),
                optional: default.map(|_| true),
                ..ParameterFact::default()
            })
        }
        "variadic_parameter_declaration" => Some(ParameterFact {
            name: "...".into(),
            mode: Some("variadic".into()),
            ..ParameterFact::default()
        }),
        _ => None,
    }
}
