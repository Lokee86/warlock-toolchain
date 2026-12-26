use std::collections::BTreeMap;

use serde_json::Value;

use crate::{DeclarationFacts, ParameterFact};

use super::ast::Ast;
use super::model::Context;
use super::syntax::{normalized_tokens, pattern_name};

/// Attach normalized `declaration-facts-v1` data to a node the adapter
/// already registered.
pub(crate) fn attach(context: &mut Context, id: &str, facts: DeclarationFacts) {
    if facts.is_empty() {
        return;
    }
    let Some(record) = context.facts.nodes.get_mut(id) else {
        return;
    };
    let mut attributes: BTreeMap<String, Value> = record
        .attributes
        .take()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    attributes.insert("declaration".into(), facts.to_value());
    record.attributes = Some(Value::Object(attributes.into_iter().collect()));
}

/// Normalized + raw visibility for an item-level declaration. Returns
/// `("private", None)` when no `visibility_modifier` is present.
pub(crate) fn visibility(item: Ast<'_>) -> (Option<String>, Option<String>) {
    let Some(modifier) = item
        .children()
        .find(|node| node.kind() == "visibility_modifier")
    else {
        return (Some("private".into()), None);
    };
    visibility_of(modifier)
}

pub(crate) fn visibility_of(modifier: Ast<'_>) -> (Option<String>, Option<String>) {
    let raw = modifier.normalized();
    let normalized = match raw.as_str() {
        "pub" => "public",
        "pub(crate)" => "crate",
        "pub(super)" => "super",
        _ => "restricted",
    };
    (Some(normalized.into()), Some(raw))
}

/// Field declaration facts: visibility, declared type, and `optional` for
/// top-level `Option<...>` types.
pub(crate) fn field(field_type: Ast<'_>, modifier: Option<Ast<'_>>) -> DeclarationFacts {
    let (visibility, visibility_raw) = match modifier {
        Some(modifier) => visibility_of(modifier),
        None => (Some("private".into()), None),
    };
    let declared_type = normalized_tokens(field_type);
    let optional = declared_type.starts_with("Option<").then_some(true);
    DeclarationFacts {
        visibility,
        visibility_raw,
        declared_type: Some(declared_type),
        optional,
        ..DeclarationFacts::default()
    }
}

/// Item declaration facts: visibility plus `const`/`static` item modifiers.
pub(crate) fn item(item: Ast<'_>, item_kind: &str) -> DeclarationFacts {
    let (visibility, visibility_raw) = visibility(item);
    DeclarationFacts {
        visibility,
        visibility_raw,
        mutable: item
            .tokens()
            .any(|token| token.kind() == "mut")
            .then_some(true),
        modifiers: item_modifiers(item, item_kind),
        ..DeclarationFacts::default()
    }
}

/// Callable declaration facts: visibility, return type, ordered parameters,
/// and `async`/`const`/`unsafe`/`extern` modifiers.
pub(crate) fn signature(item: Ast<'_>) -> DeclarationFacts {
    let (visibility, visibility_raw) = visibility(item);
    let return_type = item
        .field("return_type")
        .map(|node| normalized_tokens(node));
    DeclarationFacts {
        visibility,
        visibility_raw,
        return_type,
        parameters: parameters(item),
        modifiers: item_modifiers(item, "function_item"),
        ..DeclarationFacts::default()
    }
}

fn item_modifiers(item: Ast<'_>, item_kind: &str) -> Vec<String> {
    let mut modifiers = Vec::new();
    let item_keyword = item_kind_token(item_kind);
    for token in item.tokens() {
        if token.kind() == item_keyword {
            break;
        }
        if token.kind() == "function_modifiers" {
            for inner in token.tokens() {
                if matches!(inner.kind(), "async" | "const" | "unsafe" | "extern") {
                    modifiers.push(inner.kind().into());
                }
            }
            continue;
        }
        if matches!(token.kind(), "async" | "const" | "unsafe" | "extern") {
            modifiers.push(token.kind().into());
        }
    }
    if item_kind == "static_item" && !modifiers.iter().any(|value| value == "static") {
        modifiers.push("static".into());
    }
    if item_kind == "const_item" && !modifiers.iter().any(|value| value == "const") {
        modifiers.push("const".into());
    }
    modifiers
}

fn item_kind_token(item_kind: &str) -> &'static str {
    match item_kind {
        "const_item" => "const",
        "static_item" => "static",
        _ => "fn",
    }
}

fn parameters(item: Ast<'_>) -> Vec<ParameterFact> {
    item.field("parameters")
        .into_iter()
        .flat_map(Ast::children)
        .filter_map(parameter)
        .collect()
}

fn parameter(parameter: Ast<'_>) -> Option<ParameterFact> {
    match parameter.kind() {
        "self_parameter" => Some(ParameterFact {
            name: "self".into(),
            mode: Some(self_mode(parameter.text())),
            declared_type: Some("Self".into()),
            ..ParameterFact::default()
        }),
        "parameter" => {
            let name = parameter.field("pattern").and_then(pattern_name);
            let declared_type = parameter.field("type").map(|node| normalized_tokens(node));
            Some(ParameterFact {
                name: name.unwrap_or_default(),
                declared_type,
                ..ParameterFact::default()
            })
        }
        "variadic_parameter" => Some(ParameterFact {
            name: "...".into(),
            mode: Some("variadic".into()),
            ..ParameterFact::default()
        }),
        _ => None,
    }
}

fn self_mode(text: &str) -> String {
    if text.contains("&mut") {
        "&mut self".into()
    } else if text.starts_with('&') {
        "&self".into()
    } else {
        "self".into()
    }
}
