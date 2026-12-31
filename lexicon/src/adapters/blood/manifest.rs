//! Static parsing of `workspace.blood` and `package.blood` manifests.
//!
//! Manifests are `manifest_item` trees; the parser never executes anything.

use std::collections::BTreeSet;
use tree_sitter::{Node, Parser};

use super::model::{
    DependencySource, ManifestDependency, ManifestDependencyEntry, PackageManifest,
    WorkspaceManifest,
};

pub(crate) enum Manifest {
    Package(PackageManifest),
    Workspace(WorkspaceManifest),
}

pub(crate) fn parse(text: &str) -> Option<(Manifest, bool)> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_blood::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(text, None)?;
    let root = tree.root_node();
    let has_error = root.has_error();
    let mut cursor = root.walk();
    let manifest = root
        .named_children(&mut cursor)
        .find(|child| child.kind() == "manifest_item")?;
    let keyword = manifest
        .child(0)
        .and_then(|token| token.utf8_text(text.as_bytes()).ok())
        .unwrap_or_default();
    let field_nodes = manifest
        .named_children(&mut manifest.walk())
        .filter(|child| child.kind() == "field_initializer")
        .collect::<Vec<_>>();
    let fields = field_nodes
        .iter()
        .filter_map(|field| field_entry(text, *field))
        .collect::<Vec<_>>();
    let manifest = match keyword {
        "Workspace" => Manifest::Workspace(WorkspaceManifest {
            members: fields
                .iter()
                .find(|(name, _)| name == "members")
                .map(|(_, values)| values.clone())
                .unwrap_or_default(),
        }),
        _ => Manifest::Package(PackageManifest {
            name: scalar(&fields, "name"),
            entry: scalar(&fields, "entry"),
            deps: dependency_entries(text, &field_nodes, "deps"),
            test_deps: dependency_entries(text, &field_nodes, "test_deps"),
        }),
    };
    Some((manifest, has_error))
}

fn scalar(fields: &[(String, Vec<String>)], name: &str) -> Option<String> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, values)| values.first().cloned())
}

/// `name: "literal"` or `name: [..]` → (field name, scalar/list of strings).
fn field_entry(text: &str, field: Node) -> Option<(String, Vec<String>)> {
    let name = field_name(text, field);
    let value = field.child_by_field_name("value")?;
    Some((name, literal_values(text, value)))
}

fn field_name(text: &str, field: Node) -> String {
    field
        .child_by_field_name("name")
        .and_then(|node| node.utf8_text(text.as_bytes()).ok())
        .unwrap_or_default()
        .to_string()
}

fn node_text(text: &str, node: Node) -> String {
    node.utf8_text(text.as_bytes())
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn literal_values(text: &str, node: Node) -> Vec<String> {
    match node.kind() {
        "string" | "raw_string" | "block_string" => static_string(text, node).into_iter().collect(),
        "list_expr" => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .flat_map(|child| literal_values(text, child))
                .collect()
        }
        "primary" => node
            .named_child(0)
            .map(|child| literal_values(text, child))
            .unwrap_or_default(),
        "path" => vec![
            node.utf8_text(text.as_bytes())
                .unwrap_or_default()
                .to_string(),
        ],
        _ => Vec::new(),
    }
}

/// Parses `deps` / `test_deps` entries, preserving structured `Dep` records
/// and recording unsupported forms as explicit unresolved evidence.
fn dependency_entries(text: &str, fields: &[Node], key: &str) -> Vec<ManifestDependencyEntry> {
    let Some(field) = fields.iter().find(|field| field_name(text, **field) == key) else {
        return Vec::new();
    };
    let Some(value) = field.child_by_field_name("value") else {
        return vec![ManifestDependencyEntry::Unsupported {
            expression: node_text(text, *field),
            candidate_name: None,
        }];
    };
    dependency_values(text, value)
}

fn dependency_values(text: &str, node: Node) -> Vec<ManifestDependencyEntry> {
    let node = unwrap_primary(node);
    match node.kind() {
        "list_expr" => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .filter(|child| !child.is_extra())
                .map(|child| dependency_entry(text, child))
                .collect()
        }
        "string" | "raw_string" | "block_string" | "path" | "construct_expr" => {
            vec![dependency_entry(text, node)]
        }
        _ => vec![unsupported_dependency(text, node, None)],
    }
}

fn dependency_entry(text: &str, node: Node) -> ManifestDependencyEntry {
    let node = unwrap_primary(node);
    match node.kind() {
        "string" | "raw_string" | "block_string" | "path" => match dependency_name(text, node) {
            Some(name) => {
                ManifestDependencyEntry::Declared(ManifestDependency { name, source: None })
            }
            None => unsupported_dependency(text, node, None),
        },
        "construct_expr" => structured_dependency(text, node),
        _ => unsupported_dependency(text, node, None),
    }
}

fn dependency_name(text: &str, node: Node) -> Option<String> {
    match node.kind() {
        "string" | "raw_string" | "block_string" => static_string(text, node),
        "path" => Some(node_text(text, node)),
        _ => None,
    }
}

fn unsupported_dependency(
    text: &str,
    node: Node,
    candidate_name: Option<String>,
) -> ManifestDependencyEntry {
    ManifestDependencyEntry::Unsupported {
        expression: node_text(text, node),
        candidate_name,
    }
}

fn unwrap_primary(node: Node) -> Node {
    if node.kind() == "primary" {
        node.named_child(0).unwrap_or(node)
    } else {
        node
    }
}

fn escape_character(token: &str) -> Option<char> {
    match token {
        "\\n" => Some('\n'),
        "\\r" => Some('\r'),
        "\\t" => Some('\t'),
        "\\0" => Some('\0'),
        "\\\\" | "\\\"" | "\\'" | "\\$" => token.chars().nth(1),
        _ => {
            let hex = token
                .strip_prefix("\\x")
                .or_else(|| token.strip_prefix("\\u{")?.strip_suffix('}'))?;
            char::from_u32(u32::from_str_radix(hex, 16).ok()?)
        }
    }
}

// Decode before path normalization so an escape never becomes a separator.
fn quoted_string(text: &str, node: Node) -> Option<String> {
    let mut value = String::new();
    for part in node.named_children(&mut node.walk()) {
        let token = part.utf8_text(text.as_bytes()).ok()?;
        match part.kind() {
            "string_content" | "string_dollar_raw" => value.push_str(token),
            "string_dollar" => value.push('$'),
            "escape_sequence" => value.push(escape_character(token)?),
            _ => return None,
        }
    }
    Some(value)
}

/// Static string literal; interpolated strings are dynamic and rejected.
fn static_string(text: &str, node: Node) -> Option<String> {
    let node = unwrap_primary(node);
    if node.has_error() {
        return None;
    }
    match node.kind() {
        "string" => quoted_string(text, node),
        "raw_string" => {
            let raw = node_text(text, node);
            let raw = raw.strip_prefix('r')?;
            let hashes = raw.chars().take_while(|ch| *ch == '#').count();
            let raw = raw[hashes..].strip_prefix('"')?;
            let suffix_len = hashes + 1;
            if raw.len() < suffix_len || !raw.ends_with(&format!("\"{}", "#".repeat(hashes))) {
                return None;
            }
            Some(raw[..raw.len() - suffix_len].to_string())
        }
        "block_string" => {
            let raw = node_text(text, node);
            let inner = raw.strip_prefix("\"\"\"")?.strip_suffix("\"\"\"")?;
            Some(inner.to_string())
        }
        _ => None,
    }
}

fn constructor_children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .collect()
}

fn set_once<T>(slot: &mut Option<T>, value: Option<T>) -> bool {
    let Some(value) = value else { return false };
    slot.replace(value).is_none()
}

fn structured_dependency(text: &str, node: Node) -> ManifestDependencyEntry {
    let children = constructor_children(node);
    let Some((head, fields)) = children.split_first() else {
        return unsupported_dependency(text, node, None);
    };
    if head.kind() != "path" || node_text(text, *head) != "Dep" {
        return unsupported_dependency(text, node, None);
    }
    if fields
        .iter()
        .any(|field| field.kind() != "field_initializer")
    {
        return unsupported_dependency(text, node, None);
    }
    let mut name: Option<String> = None;
    let mut source: Option<DependencySource> = None;
    let mut supported = true;
    for field in fields {
        let value = field.child_by_field_name("value");
        // Keep reading after an unsupported field to retain the candidate name.
        supported &= match field_name(text, *field).as_str() {
            "name" => set_once(
                &mut name,
                value
                    .and_then(|v| static_string(text, v))
                    .filter(|s| !s.is_empty()),
            ),
            "source" => set_once(
                &mut source,
                value.and_then(|v| parse_dependency_source(text, v)),
            ),
            "" => false,
            _ => true,
        };
    }
    match name {
        Some(name) if supported => {
            ManifestDependencyEntry::Declared(ManifestDependency { name, source })
        }
        candidate => unsupported_dependency(text, node, candidate),
    }
}

fn valid_source_fields(text: &str, fields: &[Node]) -> bool {
    let mut names = BTreeSet::new();
    fields.iter().all(|field| {
        let name = field_name(text, *field);
        field.kind() == "field_initializer" && !name.is_empty() && names.insert(name)
    })
}

fn parse_dependency_source(text: &str, node: Node) -> Option<DependencySource> {
    let node = unwrap_primary(node);
    match node.kind() {
        "implicit_variant" => {
            let variant = node_text(text, node).trim_start_matches('.').to_string();
            (variant == "Blood").then_some(DependencySource::Blood)
        }
        "construct_expr" => {
            let children = constructor_children(node);
            let (head, fields) = children.split_first()?;
            if head.kind() != "implicit_variant" || !valid_source_fields(text, fields) {
                return None;
            }
            let variant = node_text(text, *head).trim_start_matches('.').to_string();
            match variant.as_str() {
                "Path" => {
                    let path = static_field_string(text, fields, "path")?;
                    (!path.is_empty()).then_some(DependencySource::Path(path))
                }
                "Git" => {
                    let url = static_field_string(text, fields, "url")?;
                    if url.is_empty() {
                        return None;
                    }
                    for key in ["tag", "branch", "rev", "path"] {
                        if let Some(value) = find_field(text, fields, key) {
                            static_string(text, value?)?;
                        }
                    }
                    Some(DependencySource::Git)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn find_field<'a>(text: &str, fields: &[Node<'a>], key: &str) -> Option<Option<Node<'a>>> {
    fields
        .iter()
        .find(|field| field_name(text, **field) == key)
        .map(|field| field.child_by_field_name("value"))
}

fn static_field_string(text: &str, fields: &[Node], key: &str) -> Option<String> {
    static_string(text, find_field(text, fields, key)??)
}
