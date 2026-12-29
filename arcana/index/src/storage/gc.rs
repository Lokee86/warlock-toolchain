use std::collections::BTreeSet;

use super::gc_storage::{list_objects, list_snapshots};
use super::gc_validate::add_manifest_objects;
use super::{StorageError, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GcOptions {
    pub keep_snapshots: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcPlan {
    pub(super) options: GcOptions,
    pub(super) pins: BTreeSet<String>,
    pub current_snapshot: String,
    pub preserved_snapshots: Vec<String>,
    pub delete_snapshots: Vec<String>,
    pub preserved_objects: Vec<String>,
    pub delete_objects: Vec<String>,
    pub preserved_topology_objects: Vec<String>,
    pub delete_topology_objects: Vec<String>,
    pub delete_bootstrap_snapshots: Vec<String>,
    pub delete_interstack_proofs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcResult {
    pub dry_run: bool,
    pub deleted_snapshots: Vec<String>,
    pub deleted_objects: Vec<String>,
    pub deleted_topology_objects: Vec<String>,
    pub deleted_bootstrap_snapshots: Vec<String>,
    pub deleted_interstack_proofs: Vec<String>,
    pub proof_cleanup_errors: Vec<String>,
}

impl Store {
    pub fn plan_gc(
        &self,
        options: GcOptions,
        pins: &BTreeSet<String>,
    ) -> Result<GcPlan, StorageError> {
        let (current_id, current) = self.current()?;
        let snapshots = list_snapshots(self)?;

        let mut preserved = BTreeSet::from([current_id.clone()]);
        preserved.extend(
            snapshots
                .iter()
                .take(options.keep_snapshots)
                .map(|snapshot| snapshot.id.clone()),
        );
        preserved.extend(pins.iter().cloned());

        let mut manifests = std::collections::BTreeMap::new();
        manifests.insert(current_id.clone(), current);
        let mut objects = BTreeSet::new();
        let mut topology = BTreeSet::new();
        for id in &preserved {
            let manifest = match manifests.remove(id) {
                Some(manifest) => manifest,
                None => self.load_snapshot(id).map_err(|error| {
                    super::export::operation(format!(
                        "load preserved Arcana snapshot {id}: {error}"
                    ))
                })?,
            };
            add_manifest_objects(&mut objects, &manifest)
                .map_err(|error| super::export::operation(format!("snapshot {id}: {error}")))?;
            self.add_topology_references(id, &manifest, &mut topology)?;
        }

        let snapshot_ids = snapshots
            .iter()
            .map(|snapshot| snapshot.id.clone())
            .collect::<BTreeSet<_>>();
        let delete_snapshots = snapshot_ids
            .difference(&preserved)
            .cloned()
            .collect::<Vec<_>>();
        let all_objects = list_objects(&self.root().join("objects"))?;
        let delete_objects = all_objects
            .difference(&objects)
            .cloned()
            .collect::<Vec<_>>();

        let all_topology = list_objects(&self.root().join("topology/objects"))?;
        let delete_topology_objects = all_topology.difference(&topology).cloned().collect();
        let delete_bootstrap_snapshots = self
            .list_bootstrap_snapshots()?
            .difference(&preserved)
            .cloned()
            .collect();
        let delete_interstack_proofs =
            super::gc_storage::orphaned_interstack_proofs(self, &objects)?;
        Ok(GcPlan {
            options,
            pins: pins.clone(),
            delete_interstack_proofs,
            preserved_topology_objects: topology.into_iter().collect(),
            delete_topology_objects,
            delete_bootstrap_snapshots,
            current_snapshot: current_id,
            preserved_snapshots: preserved.into_iter().collect(),
            delete_snapshots,
            preserved_objects: objects.into_iter().collect(),
            delete_objects,
        })
    }
}
