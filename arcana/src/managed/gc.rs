use std::collections::BTreeSet;
use std::ops::Deref;
use std::path::PathBuf;

use crate::publication;

use super::{GcOptions, StorageError, Store, config, consumer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcPlan {
    pub generation: String,
    pub delete_generations: Vec<String>,
    options: GcOptions,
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
    pub fn plan_gc(&self, options: GcOptions) -> Result<GcPlan, StorageError> {
        let owner = config::load_at(self.root()).map_err(StorageError::Operation)?;
        config::verify_repository(&owner.repository_root, self.root())?;
        let selection = self.pin("CURRENT")?;
        self.preview_gc(
            &selection,
            selection.pin.generation.clone(),
            options,
            owner.repository_root,
        )
    }

    fn preview_gc(
        &self,
        selected: &arcana_index::Store,
        generation: String,
        options: GcOptions,
        repository: PathBuf,
    ) -> Result<GcPlan, StorageError> {
        let pending = self.root().join("PENDING");
        config::reject_symlink_path(&pending)?;
        if pending.try_exists()? {
            return Err(StorageError::Operation(
                "recover interrupted Arcana publication before GC".into(),
            ));
        }
        let protected = consumer::pins::protected(self.root())?;
        let index = selected.plan_gc(options, &protected.snapshots)?;
        let retained = index.preserved_snapshots.iter().cloned().collect();
        let delete_generations =
            publication::graph_deletions(self.root(), &retained, &protected.generations)?;
        Ok(GcPlan {
            generation,
            options,
            index,
            delete_generations,
            protected_generations: protected.generations,
            repository,
        })
    }

    pub fn garbage_collect(
        &self,
        options: GcOptions,
        dry_run: bool,
    ) -> Result<GcResult, StorageError> {
        self.execute_gc(self.plan_gc(options)?, dry_run)
    }

    pub fn execute_gc(&self, plan: GcPlan, dry_run: bool) -> Result<GcResult, StorageError> {
        config::verify_repository(&plan.repository, self.root())?;
        let _writer = self.lock()?;
        // Readers and hooks hold shared leases. Refuse deletion while either is live.
        let guard = if dry_run {
            None
        } else {
            Some(publication::reclamation_guard(self.root())?)
        };
        let head = publication::current(self.root())?.ok_or(StorageError::NoCurrentSnapshot)?;
        let selected = self.selected(&head.snapshot_id)?;
        config::verify_repository(&plan.repository, self.root())?;
        if plan
            != self.preview_gc(
                &selected,
                head.generation,
                plan.options,
                plan.repository.clone(),
            )?
        {
            return Err(StorageError::Operation(
                "Arcana state changed since GC preview".into(),
            ));
        }
        if let Some(guard) = guard {
            let retained = plan.preserved_snapshots.iter().cloned().collect();
            publication::prune_graphs(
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
