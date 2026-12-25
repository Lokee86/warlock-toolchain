//! Static parsing of `workspace.blood` and `package.blood` manifests.
//!
//! Manifests are `manifest_item` trees; the parser never executes anything.

use tree_sitter::{Node, Parser};

use super::model::{PackageManifest, WorkspaceManifest};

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
    let fields = manifest
        .named_children(&mut manifest.walk())
        .filter(|child| child.kind() == "field_initializer")
        .filter_map(|field| field_entry(text, field))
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
            deps: values(&fields, "deps"),
            test_deps: values(&fields, "test_deps"),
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

fn values(fields: &[(String, Vec<String>)], name: &str) -> Vec<String> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, values)| values.clone())
        .unwrap_or_default()
}

/// `name: "literal"` or `name: [..]` → (field name, scalar/list of strings).
fn field_entry(text: &str, field: Node) -> Option<(String, Vec<String>)> {
    let name = field
        .child_by_field_name("name")
        .and_then(|node| node.utf8_text(text.as_bytes()).ok())
        .unwrap_or_default()
        .to_string();
    let value = field.child_by_field_name("value")?;
    Some((name, literal_values(text, value)))
}

fn literal_values(text: &str, node: Node) -> Vec<String> {
    match node.kind() {
        "string" | "raw_string" | "block_string" => {
            vec![unquote(node.utf8_text(text.as_bytes()).unwrap_or_default())]
        }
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

fn unquote(text: &str) -> String {
    text.trim_matches('"').to_string()
}
