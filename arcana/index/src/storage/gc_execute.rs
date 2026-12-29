use std::fs;
use std::path::PathBuf;

use super::export::operation;
use super::{GcPlan, GcResult, StorageError, Store};

impl Store {
    pub fn execute_gc_locked(&self, plan: GcPlan, dry_run: bool) -> Result<GcResult, StorageError> {
        if self.plan_gc(plan.options, &plan.pins)? != plan {
            return Err(operation("Arcana index changed since GC preview"));
        }
        let mut result = GcResult {
            dry_run,
            deleted_snapshots: Vec::new(),
            deleted_objects: Vec::new(),
            deleted_topology_objects: Vec::new(),
            deleted_bootstrap_snapshots: Vec::new(),
            deleted_interstack_proofs: Vec::new(),
            proof_cleanup_errors: Vec::new(),
        };
        if dry_run {
            result.deleted_snapshots = plan.delete_snapshots;
            result.deleted_objects = plan.delete_objects;
            result.deleted_topology_objects = plan.delete_topology_objects;
            result.deleted_bootstrap_snapshots = plan.delete_bootstrap_snapshots;
            result.deleted_interstack_proofs = plan.delete_interstack_proofs;
            return Ok(result);
        }

        result.deleted_bootstrap_snapshots =
            self.delete_bootstraps(plan.delete_bootstrap_snapshots)?;
        result.deleted_snapshots =
            self.delete_index_files(plan.delete_snapshots, "snapshot", Self::snapshot_path)?;
        result.deleted_objects =
            self.delete_index_files(plan.delete_objects, "object", Self::object_path)?;
        result.deleted_topology_objects = self.delete_index_files(
            plan.delete_topology_objects,
            "topology",
            Self::topology_path,
        )?;
        self.delete_proofs(plan.delete_interstack_proofs, &mut result);
        Ok(result)
    }

    fn delete_bootstraps(&self, snapshots: Vec<String>) -> Result<Vec<String>, StorageError> {
        for snapshot in &snapshots {
            let (directory, files) = self.gc_bootstrap_files(snapshot)?;
            for file in files {
                crate::config::reject_symlink_path(&file)?;
                fs::remove_file(file)?;
            }
            fs::remove_dir(directory)?;
        }
        Ok(snapshots)
    }

    fn delete_index_files(
        &self,
        ids: Vec<String>,
        kind: &str,
        resolve: fn(&Self, &str) -> PathBuf,
    ) -> Result<Vec<String>, StorageError> {
        for id in &ids {
            let path = resolve(self, id);
            crate::config::reject_symlink_path(&path)?;
            fs::remove_file(&path)
                .map_err(|error| operation(format!("delete Arcana {kind} {id}: {error}")))?;
        }
        Ok(ids)
    }

    fn delete_proofs(&self, proofs: Vec<String>, result: &mut GcResult) {
        // Proofs are disposable cache files. Preserve the deletion receipt if
        // cleanup fails after snapshots or objects have already been removed.
        let dir = self.root().join("interstack-proofs");
        for id in proofs {
            let path = dir.join(format!("{}.json", id.trim_start_matches("sha256:")));
            match crate::config::reject_symlink_path(&path).and_then(|()| fs::remove_file(path)) {
                Ok(()) => result.deleted_interstack_proofs.push(id),
                Err(error) => result.proof_cleanup_errors.push(format!("{id}: {error}")),
            }
        }
    }
}
