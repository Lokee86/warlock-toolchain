use std::collections::{BTreeMap, BTreeSet};

use crate::FactRecord;

use super::dependency_index_build::write_shards;
use super::dependency_index_delta_links::{refresh_links, update_lookup};
use super::dependency_index_model::{FileTopology, IndexRoot, VERSION, language_signature};
use super::dependency_index_partition::Partitions;
use super::dependency_index_parts::{file_records, shared_nodes};
use super::{LanguageEntry, StorageError, Store};

impl Store {
    pub(super) fn index_incremental_language(
        &self,
        previous: &LanguageEntry,
        next: &LanguageEntry,
        records: &BTreeMap<String, Vec<&FactRecord>>,
        changed: &BTreeSet<String>,
        removed: &BTreeSet<String>,
    ) -> Result<String, StorageError> {
        let started = crate::perf::start();
        let id = self.previous_index_id(previous)?;
        let mut root = self.validated_index(&id, previous)?;
        // Version 1 roots predate the shared-path lookup.
        let mut fact_reads = 0;
        if root.version == 1 {
            root.shared_paths = write_shards(self, self.shared_paths(previous, &mut fact_reads)?)?;
        }

        let known = next
            .files
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|file| file.path.clone())
            .collect::<BTreeSet<_>>();
        let touched = changed.union(removed).cloned().collect::<BTreeSet<_>>();
        let mut delta = DependencyDelta::new(self, root);
        delta.reconcile_shared_paths(self, previous, next, &known, &touched, &mut fact_reads)?;
        let updated = delta.reconcile_files(records, &known, &touched)?;
        let affected = delta.update_owners(&touched)?;
        let ownership_stable = delta.changed_ids.is_empty() && removed.is_empty();
        refresh_links(
            &mut delta.files,
            &mut delta.owners,
            &affected,
            &updated,
            &known,
            ownership_stable,
        )?;

        let (root, loaded_partitions, rewritten_partitions) = delta.finish(next)?;
        let id = self.write_index_object(&root)?;
        if let Some(started) = started {
            crate::perf::emit(
                "scan.dependency_index_delta",
                started.elapsed(),
                &[
                    ("changed_files", touched.len() as u64),
                    ("affected_files", affected.len() as u64),
                    ("loaded_partitions", loaded_partitions),
                    ("rewritten_partitions", rewritten_partitions),
                    ("fact_object_reads", fact_reads),
                ],
            );
        }
        Ok(id)
    }

    fn shared_paths(
        &self,
        entry: &LanguageEntry,
        reads: &mut u64,
    ) -> Result<BTreeMap<String, BTreeSet<String>>, StorageError> {
        if entry.shared_object_id.is_empty() {
            return Ok(BTreeMap::new());
        }
        let object = self.load_object(&entry.shared_object_id)?;
        entry.validate_object_owner(&object, None)?;
        *reads += 1;
        Ok(shared_nodes(&object.records.iter().collect::<Vec<_>>()))
    }

    fn previous_index_id(&self, previous: &LanguageEntry) -> Result<String, StorageError> {
        if !previous.dependency_index_id.is_empty() {
            return Ok(previous.dependency_index_id.clone());
        }
        let (snapshot, manifest) = self.current()?;
        if manifest.language(&previous.language) != Some(previous) {
            return Err(StorageError::UnsafeIndexDelta(
                "previous language entry does not match CURRENT".into(),
            ));
        }
        self.index_for_snapshot(&snapshot, previous)
    }
}

struct DependencyDelta<'a> {
    files: Partitions<'a, FileTopology>,
    owners: Partitions<'a, String>,
    refs: Partitions<'a, BTreeSet<String>>,
    unresolved: Partitions<'a, BTreeSet<String>>,
    shared: Partitions<'a, BTreeSet<String>>,
    changed_ids: BTreeSet<String>,
    desired_owners: BTreeMap<String, String>,
}

impl<'a> DependencyDelta<'a> {
    fn new(store: &'a Store, root: IndexRoot) -> Self {
        Self {
            files: Partitions::new(store, root.files),
            owners: Partitions::new(store, root.nodes),
            refs: Partitions::new(store, root.references),
            unresolved: Partitions::new(store, root.unresolved),
            shared: Partitions::new(store, root.shared_paths),
            changed_ids: BTreeSet::new(),
            desired_owners: BTreeMap::new(),
        }
    }

    fn reconcile_shared_paths(
        &mut self,
        store: &Store,
        previous: &LanguageEntry,
        next: &LanguageEntry,
        known: &BTreeSet<String>,
        touched: &BTreeSet<String>,
        fact_reads: &mut u64,
    ) -> Result<(), StorageError> {
        if previous.shared_object_id == next.shared_object_id {
            return Ok(());
        }
        let old_paths = store.shared_paths(previous, fact_reads)?;
        let new_paths = store.shared_paths(next, fact_reads)?;
        update_shared_paths(
            &mut self.shared,
            &old_paths,
            &new_paths,
            known,
            touched,
            &mut self.changed_ids,
        )
    }

    fn reconcile_files(
        &mut self,
        records: &BTreeMap<String, Vec<&FactRecord>>,
        known: &BTreeSet<String>,
        touched: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, Option<FileTopology>>, StorageError> {
        self.files.prefetch(touched.iter().map(String::as_str))?;
        self.shared.prefetch(touched.iter().map(String::as_str))?;
        let mut updated = BTreeMap::new();
        for path in touched {
            let next = self.reconcile_file(path, records, known.contains(path))?;
            updated.insert(path.clone(), next);
        }
        Ok(updated)
    }

    fn reconcile_file(
        &mut self,
        path: &str,
        records: &BTreeMap<String, Vec<&FactRecord>>,
        known: bool,
    ) -> Result<Option<FileTopology>, StorageError> {
        let old = self.files.get(path)?;
        let next = if known {
            Some(file_records(
                records.get(path).map(Vec::as_slice).unwrap_or(&[]),
            ))
        } else {
            None
        };
        let empty = FileTopology::default();
        let old_data = old.as_ref().unwrap_or(&empty);
        let next_data = next.as_ref().unwrap_or(&empty);
        self.changed_ids.extend(
            old_data
                .nodes
                .symmetric_difference(&next_data.nodes)
                .cloned(),
        );
        for id in &next_data.nodes {
            assign(&mut self.desired_owners, id, path)?;
        }
        // Shared-node path ownership overrides local node ownership.
        for id in self.shared.get(path)?.unwrap_or_default() {
            if known {
                assign(&mut self.desired_owners, &id, path)?;
            }
            if !known || old.is_none() {
                self.changed_ids.insert(id);
            }
        }
        update_lookup(
            &mut self.refs,
            path,
            &old_data.referenced_nodes,
            &next_data.referenced_nodes,
        )?;
        update_lookup(
            &mut self.unresolved,
            path,
            &old_data.unresolved_candidates,
            &next_data.unresolved_candidates,
        )?;
        Ok(next)
    }

    fn update_owners(
        &mut self,
        touched: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>, StorageError> {
        let mut affected = touched.clone();
        self.refs
            .prefetch(self.changed_ids.iter().map(String::as_str))?;
        self.owners
            .prefetch(self.changed_ids.iter().map(String::as_str))?;
        for id in &self.changed_ids {
            affected.extend(self.refs.get(id)?.unwrap_or_default());
            let old = self.owners.get(id)?;
            match self.desired_owners.get(id) {
                Some(path) => {
                    if old
                        .as_ref()
                        .is_some_and(|owner| !touched.contains(owner) && owner != path)
                    {
                        return Err(StorageError::UnsafeIndexDelta(format!(
                            "node {id} has conflicting retained ownership"
                        )));
                    }
                    self.owners.set(id, Some(path.clone()))?;
                }
                None if old.as_ref().is_some_and(|owner| touched.contains(owner)) => {
                    self.owners.set(id, None)?;
                }
                None => {}
            }
        }
        Ok(affected)
    }

    fn finish(self, next: &LanguageEntry) -> Result<(IndexRoot, u64, u64), StorageError> {
        let (files, file_reads, file_writes) = self.files.finish()?;
        let (nodes, owner_reads, owner_writes) = self.owners.finish()?;
        let (references, ref_reads, ref_writes) = self.refs.finish()?;
        let (unresolved, unresolved_reads, unresolved_writes) = self.unresolved.finish()?;
        let (shared_paths, shared_reads, shared_writes) = self.shared.finish()?;
        let root = IndexRoot {
            version: VERSION,
            language_signature: language_signature(next)?,
            files,
            nodes,
            references,
            unresolved,
            shared_paths,
        };
        Ok((
            root,
            file_reads + owner_reads + ref_reads + unresolved_reads + shared_reads,
            file_writes + owner_writes + ref_writes + unresolved_writes + shared_writes,
        ))
    }
}

// A shared merge may add or remove directories outside the edited paths.
// Reconcile those shards too, and invalidate users of changed file-owned IDs.
fn update_shared_paths(
    shared: &mut Partitions<'_, BTreeSet<String>>,
    old: &BTreeMap<String, BTreeSet<String>>,
    new: &BTreeMap<String, BTreeSet<String>>,
    known: &BTreeSet<String>,
    touched: &BTreeSet<String>,
    changed_ids: &mut BTreeSet<String>,
) -> Result<(), StorageError> {
    let empty = BTreeSet::new();
    for path in old
        .keys()
        .chain(new.keys().filter(|p| !old.contains_key(*p)))
    {
        let before = old.get(path).unwrap_or(&empty);
        let after = new.get(path).unwrap_or(&empty);
        if before == after {
            continue;
        }
        if touched.contains(path) {
            changed_ids.extend(before.symmetric_difference(after).cloned());
        } else if known.contains(path) {
            return Err(StorageError::UnsafeIndexDelta(format!(
                "shared ownership changed for retained file {path:?}"
            )));
        }
        shared.set(path, new.get(path).cloned())?;
    }
    Ok(())
}

fn assign(
    desired: &mut BTreeMap<String, String>,
    id: &str,
    owner: &str,
) -> Result<(), StorageError> {
    if desired
        .insert(id.to_owned(), owner.to_owned())
        .is_some_and(|previous| previous != owner)
    {
        return Err(StorageError::UnsafeIndexDelta(format!(
            "node {id} has multiple new owners"
        )));
    }
    Ok(())
}
