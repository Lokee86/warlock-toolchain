//! A single, process-local node table. No session retains a pin or trusts a
//! path, mtime or generation ID in place of authenticating the referenced files.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::Value;

use super::{LookupNode, SnapshotLookup};

const MAX_RETAINED_BYTES: usize = 96 * 1024 * 1024;
static LAST: Mutex<Option<(PathBuf, SnapshotLookup)>> = Mutex::new(None);

pub(super) fn get(root: &Path, snapshot: &str) -> Option<SnapshotLookup> {
    let guard = LAST.lock().ok()?;
    let (path, lookup) = guard.as_ref()?;
    (path == root && lookup.snapshot_id == snapshot).then(|| lookup.clone())
}

pub(super) fn remember(root: &Path, lookup: &SnapshotLookup) {
    debug_assert!(!lookup.relationships_loaded);
    if !fits(lookup, root, MAX_RETAINED_BYTES) {
        return;
    }
    // Drop a retired table outside the lock. Requests already using it keep
    // their own reference and see the original immutable contents.
    let next = (root.to_owned(), lookup.clone());
    if let Ok(mut guard) = LAST.lock() {
        let prior = guard.replace(next);
        drop(guard);
        drop(prior);
    }
}

fn fits(lookup: &SnapshotLookup, root: &Path, budget: usize) -> bool {
    let table = lookup.nodes.capacity() * size_of::<LookupNode>();
    let mut total = table + root.as_os_str().len() + lookup.snapshot_id.capacity();
    for item in lookup.nodes.iter() {
        let n = &item.node;
        total += item.languages.capacity() * size_of::<String>()
            + n.id.capacity()
            + n.kind.capacity()
            + n.name.capacity()
            + n.path.capacity()
            + n.qualified_name.capacity()
            + n.content_id.as_ref().map_or(0, String::capacity)
            + n.owner.as_ref().map_or(0, String::capacity)
            + n.span.as_ref().map_or(0, |s| s.path.capacity());
        for language in &item.languages {
            total = total.saturating_add(language.capacity());
        }
        total = total.saturating_add(n.attributes.as_ref().map_or(0, attribute_cost));
        if total > budget {
            return false;
        }
    }
    total <= budget
}

fn attribute_cost(value: &Value) -> usize {
    match value {
        Value::String(s) => s.capacity(),
        Value::Array(items) => items
            .iter()
            .fold(items.capacity() * size_of::<Value>(), |cost, item| {
                cost.saturating_add(attribute_cost(item))
            }),
        // Budget a full tree node for each field, including partially filled nodes.
        Value::Object(map) => map.iter().fold(0usize, |cost, (key, item)| {
            cost.saturating_add(1024 + key.capacity())
                .saturating_add(attribute_cost(item))
        }),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn budget_counts_nested_attributes_and_reserved_string_capacity() {
        let mut reserved = String::with_capacity(8192);
        reserved.push('x');
        let mut lookup = SnapshotLookup {
            snapshot_id: "id".into(),
            nodes: Arc::new(Vec::new()),
            edges: Vec::new(),
            unresolved: Vec::new(),
            relationships_loaded: false,
            source_files: Vec::new(),
        };
        let root = Path::new("state");
        assert!(fits(&lookup, root, 4000));
        let mut attributes = serde_json::json!({"tags":[]});
        attributes["tags"] = Value::Array(vec![Value::String(reserved)]);
        Arc::get_mut(&mut lookup.nodes).unwrap().push(LookupNode {
            languages: vec!["python".into()],
            node: crate::NodeRecord {
                attributes: Some(attributes),
                content_id: None,
                id: "1".into(),
                kind: "function".into(),
                name: "f".into(),
                owner: None,
                path: "a.py".into(),
                qualified_name: "a.f".into(),
                span: None,
            },
        });
        assert!(!fits(&lookup, root, 4000));
        assert!(fits(&lookup, root, MAX_RETAINED_BYTES));
    }
}
