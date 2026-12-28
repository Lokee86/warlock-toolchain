use std::collections::BTreeSet;
use std::ops::Deref;
use std::path::PathBuf;

use arcana_index::StorageError;

use crate::publication::{
    current,
    gc::{graph_deletions, prune_graphs},
    reclamation_guard,
};

use super::{
    config::{load_at, reject_symlink_path, verify_repository},
    consumer::pins::protected,
    store::Store,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcPlan {
    pub generation: String,
    pub delete_generations: Vec<String>,
    keep_snapshots: usize,
    index: arcana_index::GcPlan,
    protected_generations: BTreeSet<String>,
    repository: PathBuf,
}

impl Deref for GcPlan {
    type Target = arcana_index::GcPlan;
    fn deref(&self) -> &Self::Target {
        &self.index
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcResult {
    pub deleted_generations: Vec<String>,
    index: arcana_index::GcResult,
}

impl Deref for GcResult {
    type Target = arcana_index::GcResult;
    fn deref(&self) -> &Self::Target {
        &self.index
    }
}

impl Store {
    pub fn plan_gc(&self, keep_snapshots: usize) -> Result<GcPlan, StorageError> {
        let owner = load_at(self.root()).map_err(StorageError::Operation)?;
        verify_repository(&owner.repository_root, self.root())?;
        let selection = self.pin("CURRENT")?;
        self.preview_gc(
            &selection,
            selection.pin.generation.clone(),
            keep_snapshots,
            owner.repository_root,
        )
    }

    fn preview_gc(
        &self,
        selected: &arcana_index::Store,
        generation: String,
        keep_snapshots: usize,
        repository: PathBuf,
    ) -> Result<GcPlan, StorageError> {
        let pending = self.root().join("PENDING");
        reject_symlink_path(&pending)?;
        if pending.try_exists()? {
            return Err(StorageError::Operation(
                "recover interrupted Arcana publication before GC".into(),
            ));
        }
        let protected = protected(self.root())?;
        let index = selected.plan_gc(
            arcana_index::GcOptions { keep_snapshots },
            &protected.snapshots,
        )?;
        let retained = index.preserved_snapshots.iter().cloned().collect();
        let delete_generations = graph_deletions(self.root(), &retained, &protected.generations)?;
        Ok(GcPlan {
            generation,
            keep_snapshots,
            index,
            delete_generations,
            protected_generations: protected.generations,
            repository,
        })
    }

    pub fn garbage_collect(
        &self,
        keep_snapshots: usize,
        dry_run: bool,
    ) -> Result<GcResult, StorageError> {
        self.execute_gc(self.plan_gc(keep_snapshots)?, dry_run)
    }

    pub fn execute_gc(&self, plan: GcPlan, dry_run: bool) -> Result<GcResult, StorageError> {
        verify_repository(&plan.repository, self.root())?;
        let _writer = self.lock()?;
        // Readers and hooks hold shared leases. Refuse deletion while either is live.
        let guard = if dry_run {
            None
        } else {
            Some(reclamation_guard(self.root())?)
        };
        let head = current(self.root())?.ok_or(StorageError::NoCurrentSnapshot)?;
        let selected = self.selected(&head.snapshot_id)?;
        verify_repository(&plan.repository, self.root())?;
        if plan
            != self.preview_gc(
                &selected,
                head.generation,
                plan.keep_snapshots,
                plan.repository.clone(),
            )?
        {
            return Err(StorageError::Operation(
                "Arcana state changed since GC preview".into(),
            ));
        }
        if let Some(guard) = guard {
            let retained = plan.preserved_snapshots.iter().cloned().collect();
            prune_graphs(
                self.root(),
                &retained,
                &plan.protected_generations,
                &plan.delete_generations,
                &guard,
            )?;
            // Keep exclusive reclamation through the last index deletion.
            let index = selected.execute_gc_locked(plan.index, false)?;
            drop(guard);
            return Ok(GcResult {
                deleted_generations: plan.delete_generations,
                index,
            });
        }
        Ok(GcResult {
            deleted_generations: plan.delete_generations,
            index: selected.execute_gc_locked(plan.index, true)?,
        })
    }
}
