use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::FactRecord;
use crate::facts::compare_records;

use super::analysis::{normalize_owner_cow, normalized_paths};
use super::materialize_support::materialization;
use super::{FileEntry, LanguageEntry, StorageError, Store};

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn merge_language_shared_object(
        &self,
        entry: &LanguageEntry,
        previous: &LanguageEntry,
        updates: &[&FactRecord],
        owned_updates: &BTreeMap<String, Vec<&FactRecord>>,
        changed_files: &[String],
        removed_files: &[String],
        surviving_files: &BTreeMap<String, FileEntry>,
    ) -> Result<String, StorageError> {
        let started = crate::perf::start();
        if previous.shared_object_id.is_empty() {
            let mut records: Vec<_> = updates.iter().map(|record| (*record).clone()).collect();
            crate::facts::sort_records(&mut records)
                .map_err(|error| materialization(error.to_string()))?;
            let id = self.write_language_shared_records(entry, &records)?;
            if let Some(started) = started {
                crate::perf::emit(
                    "scan.shared_merge",
                    started.elapsed(),
                    &[
                        ("previous_shared_records", 0),
                        ("changed_file_objects_decoded", 0),
                        ("fact_object_reads", 0),
                        ("reused_shared_object", 0),
                    ],
                );
            }
            return Ok(id);
        }

        let mut shared = self.load_object(&previous.shared_object_id)?;
        let previous_shared_records = shared.records.len() as u64;
        let mut changed_file_objects = 0_u64;
        let mut invalidated: HashSet<String> =
            normalized_paths(changed_files).into_iter().collect();
        invalidated.extend(normalized_paths(removed_files));

        // A touched target is not automatically an invalid target. Scoped
        // analysis cannot regenerate edges originating in untouched modules;
        // discard those edges only when the touched target's exported identity
        // or semantic metadata actually changed.
        let replacement_nodes = owned_updates
            .values()
            .flat_map(|records| records.iter().copied())
            .chain(updates.iter().copied())
            .filter_map(|record| match record {
                FactRecord::Node(node) => Some((node.id.as_str(), node)),
                _ => None,
            })
            .collect::<HashMap<_, _>>();
        let mut invalidated_nodes = invalidated_shared_nodes(
            &shared.records,
            &invalidated,
            &replacement_nodes,
            &surviving_directories(surviving_files.keys()),
        );

        // Attribute unowned shared edges/unresolved records to the file that
        // produced them through their source node: the scoped stream
        // re-derives every record a changed file emitted (and a removed file
        // can never emit again), so such records must be invalidated even
        // when both endpoint nodes survive.
        let source_paths = self.collect_source_paths(
            &shared.records,
            previous,
            &invalidated,
            &replacement_nodes,
            &mut invalidated_nodes,
            &mut changed_file_objects,
        )?;

        // Deduplicate `updates` with last-wins semantics for nodes sharing
        // `(id, kind, path, qualified_name)` and exact deduplication for edges/unresolved.
        let mut update_nodes = HashMap::<(&str, &str, &str, &str), &FactRecord>::new();
        let mut update_other = Vec::new();
        for &record in updates {
            match record {
                FactRecord::Node(node) => {
                    update_nodes.insert(node_merge_key(node), record);
                }
                FactRecord::Edge(_) | FactRecord::Unresolved(_) => {
                    update_other.push(record);
                }
            }
        }
        update_other.sort_by(|left, right| compare_records(left, right));
        update_other.dedup_by(|left, right| compare_records(left, right) == Ordering::Equal);
        let mut sorted_updates =
            Vec::with_capacity(update_nodes.len().saturating_add(update_other.len()));
        sorted_updates.extend(update_nodes.values().copied());
        sorted_updates.extend(update_other);
        sorted_updates.sort_by(|left, right| compare_records(left, right));

        let header_matches = shared.language == entry.language
            && shared.owner.is_empty()
            && shared.source_content_id.is_empty()
            && shared.adapter_version == entry.adapter_version
            && shared.schema_version == entry.schema_version
            && shared.analysis_config_id == entry.analysis_config_id;
        let strictly_sorted = shared
            .records
            .windows(2)
            .all(|pair| compare_records(&pair[0], &pair[1]) == Ordering::Less);

        if header_matches && strictly_sorted && !shared.records.is_empty() {
            let removed_all_replaced = shared.records.iter().all(|record| {
                let removed = record_invalidated(
                    record,
                    &invalidated,
                    &invalidated_nodes,
                    &source_paths,
                ) || matches!(
                    record,
                    FactRecord::Node(node) if update_nodes.contains_key(&node_merge_key(node))
                );
                !removed
                    || sorted_updates
                        .binary_search_by(|update| compare_records(update, record))
                        .is_ok()
            });
            if removed_all_replaced && all_updates_identical(&shared.records, &sorted_updates) {
                if let Some(started) = started {
                    crate::perf::emit(
                        "scan.shared_merge",
                        started.elapsed(),
                        &[
                            ("previous_shared_records", previous_shared_records),
                            ("changed_file_objects_decoded", changed_file_objects),
                            ("fact_object_reads", 1 + changed_file_objects),
                            ("reused_shared_object", 1),
                        ],
                    );
                }
                return Ok(previous.shared_object_id.clone());
            }
        }

        shared.records.retain(|record| {
            if record_invalidated(record, &invalidated, &invalidated_nodes, &source_paths) {
                return false;
            }
            if let FactRecord::Node(node) = record
                && update_nodes.contains_key(&node_merge_key(node))
            {
                return false;
            }
            true
        });

        let records = if strictly_sorted {
            merge_sorted_records(shared.records, &sorted_updates)
        } else {
            let mut combined = shared.records;
            combined.extend(sorted_updates.into_iter().cloned());
            crate::facts::sort_records(&mut combined)
                .map_err(|error| materialization(error.to_string()))?;
            combined.dedup_by(|left, right| compare_records(left, right) == Ordering::Equal);
            combined
        };

        let id = self.write_language_shared_records(entry, &records)?;
        if let Some(started) = started {
            crate::perf::emit(
                "scan.shared_merge",
                started.elapsed(),
                &[
                    ("previous_shared_records", previous_shared_records),
                    ("changed_file_objects_decoded", changed_file_objects),
                    ("fact_object_reads", 1 + changed_file_objects),
                    ("reused_shared_object", 0),
                ],
            );
        }
        Ok(id)
    }

    /// Map every node id to the normalized path of the file that produced
    /// it: shared nodes by their own `path`, plus nodes owned by changed or
    /// removed files. Stale node ids from those file objects are also
    /// invalidated unless the scoped stream emits a stable replacement.
    fn collect_source_paths(
        &self,
        shared_records: &[FactRecord],
        previous: &LanguageEntry,
        invalidated: &HashSet<String>,
        replacement_nodes: &HashMap<&str, &crate::NodeRecord>,
        invalidated_nodes: &mut HashSet<String>,
        changed_file_objects: &mut u64,
    ) -> Result<HashMap<String, String>, StorageError> {
        let mut source_paths = HashMap::<String, String>::new();
        for record in shared_records {
            if let FactRecord::Node(node) = record
                && let Some(path) = normalize_owner_cow(&node.path)
            {
                source_paths.insert(node.id.clone(), path.into_owned());
            }
        }
        for file in previous.files.as_deref().unwrap_or_default() {
            if !invalidated.contains(&file.path) {
                continue;
            }
            let object = self.load_object(&file.object_id)?;
            *changed_file_objects += 1;
            if let Some(path) = normalize_owner_cow(&file.path) {
                for record in &object.records {
                    if let FactRecord::Node(node) = record {
                        source_paths
                            .entry(node.id.clone())
                            .or_insert_with(|| path.clone().into_owned());
                    }
                }
            }
            invalidated_nodes.extend(object.records.iter().filter_map(|record| {
                match record {
                    FactRecord::Node(node)
                        if !replacement_nodes
                            .get(node.id.as_str())
                            .is_some_and(|new| stable_dependency_target(node, new)) =>
                    {
                        Some(node.id.clone())
                    }
                    _ => None,
                }
            }));
        }
        Ok(source_paths)
    }
}

fn surviving_directories<'a>(paths: impl Iterator<Item = &'a String>) -> HashSet<String> {
    let mut directories = HashSet::new();
    for path in paths {
        let Some(normalized) = normalize_owner_cow(path) else {
            continue;
        };
        let mut prefix = normalized.as_ref();
        while let Some((parent, _)) = prefix.rsplit_once('/') {
            directories.insert(parent.to_owned());
            prefix = parent;
        }
        // Every surviving file implies the repository root directory.
        directories.insert(".".to_owned());
    }
    directories
}

/// Shared `node` records that a scoped merge must drop: nodes whose paths
/// were touched and whose identity is not reproduced by a stable replacement,
/// plus `directory` containers no longer backed by a surviving file.
fn invalidated_shared_nodes(
    shared_records: &[FactRecord],
    invalidated: &HashSet<String>,
    replacement_nodes: &HashMap<&str, &crate::NodeRecord>,
    surviving_dirs: &HashSet<String>,
) -> HashSet<String> {
    let mut invalidated_nodes = HashSet::new();
    for record in shared_records {
        if let FactRecord::Node(node) = record
            && record_touches_paths(record, invalidated)
            && !replacement_nodes
                .get(node.id.as_str())
                .is_some_and(|new| stable_dependency_target(node, new))
        {
            invalidated_nodes.insert(node.id.clone());
        }
    }
    // Directories only exist as containers for surviving files. When the
    // last file under a directory is removed its shared `directory` node
    // (and every edge touching it) must be invalidated so the merge matches
    // a clean full scan exactly.
    for record in shared_records {
        if let FactRecord::Node(node) = record
            && node.kind == "directory"
            && !surviving_dirs.contains(&node.path)
            && !normalize_owner_cow(&node.path)
                .is_some_and(|path| surviving_dirs.contains(path.as_ref()))
            && !replacement_nodes.contains_key(node.id.as_str())
        {
            invalidated_nodes.insert(node.id.clone());
        }
    }
    invalidated_nodes
}

fn all_updates_identical(existing: &[FactRecord], sorted_updates: &[&FactRecord]) -> bool {
    sorted_updates.iter().all(|update| {
        let Ok(index) = existing.binary_search_by(|record| compare_records(record, update)) else {
            return false;
        };
        if let FactRecord::Node(node) = update {
            let key = node_merge_key(node);
            let prev_same = index > 0
                && matches!(
                    &existing[index - 1],
                    FactRecord::Node(other) if node_merge_key(other) == key
                );
            let next_same = index + 1 < existing.len()
                && matches!(
                    &existing[index + 1],
                    FactRecord::Node(other) if node_merge_key(other) == key
                );
            if prev_same || next_same {
                return false;
            }
        }
        true
    })
}

fn merge_sorted_records(
    retained: Vec<FactRecord>,
    sorted_updates: &[&FactRecord],
) -> Vec<FactRecord> {
    let mut merged = Vec::with_capacity(retained.len().saturating_add(sorted_updates.len()));
    let mut left_iter = retained.into_iter().peekable();
    let mut right_iter = sorted_updates.iter().copied().peekable();
    while let (Some(left), Some(right)) = (left_iter.peek(), right_iter.peek()) {
        match compare_records(left, right) {
            Ordering::Less => merged.push(left_iter.next().expect("peeked left")),
            Ordering::Greater => merged.push((*right_iter.next().expect("peeked right")).clone()),
            Ordering::Equal => {
                let _ = left_iter.next();
                merged.push((*right_iter.next().expect("peeked right")).clone());
            }
        }
    }
    merged.extend(left_iter);
    merged.extend(right_iter.cloned());
    merged
}

fn node_merge_key(node: &crate::NodeRecord) -> (&str, &str, &str, &str) {
    (
        node.id.as_str(),
        node.kind.as_str(),
        node.path.as_str(),
        node.qualified_name.as_str(),
    )
}

fn stable_dependency_target(old: &crate::NodeRecord, new: &crate::NodeRecord) -> bool {
    // File byte hashes change for comment edits; a file node retains its
    // identity/relationships when every other exported field is unchanged.
    if old.kind == "file" && new.kind == "file" {
        old.id == new.id
            && old.name == new.name
            && old.path == new.path
            && old.qualified_name == new.qualified_name
            && old.owner == new.owner
            && old.span == new.span
            && old.attributes == new.attributes
    } else {
        old == new
    }
}

fn record_invalidated(
    record: &FactRecord,
    paths: &HashSet<String>,
    node_ids: &HashSet<String>,
    source_paths: &HashMap<String, String>,
) -> bool {
    if record_touches_paths(record, paths) {
        return true;
    }
    match record {
        FactRecord::Node(node) => node_ids.contains(&node.id),
        FactRecord::Edge(edge) => {
            node_ids.contains(&edge.source)
                || node_ids.contains(&edge.target)
                || source_paths
                    .get(&edge.source)
                    .is_some_and(|path| paths.contains(path.as_str()))
        }
        FactRecord::Unresolved(value) => {
            node_ids.contains(&value.source)
                || source_paths
                    .get(&value.source)
                    .is_some_and(|path| paths.contains(path.as_str()))
        }
    }
}

fn record_touches_paths(record: &FactRecord, paths: &HashSet<String>) -> bool {
    if let Some(owner) = record.owner()
        && path_in_set(owner, paths)
    {
        return true;
    }
    if let Some(span) = record.span()
        && path_in_set(&span.path, paths)
    {
        return true;
    }
    if let FactRecord::Node(node) = record
        && path_in_set(&node.path, paths)
    {
        return true;
    }
    false
}

fn path_in_set(path: &str, paths: &HashSet<String>) -> bool {
    normalize_owner_cow(path).is_some_and(|normalized| paths.contains(normalized.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::node_merge_key;
    use crate::NodeRecord;

    #[test]
    fn node_merge_key_ignores_mutable_payload() {
        let mut left = NodeRecord {
            attributes: None,
            content_id: None,
            id: "id".into(),
            kind: "module".into(),
            name: "name".into(),
            owner: None,
            path: "a.py".into(),
            qualified_name: "a".into(),
            span: None,
        };
        let mut right = left.clone();
        right.name = "changed".into();
        left.attributes = Some(serde_json::json!({"old": true}));
        assert_eq!(node_merge_key(&left), node_merge_key(&right));
    }
}
