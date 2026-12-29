use std::io;
use std::path::{Path, PathBuf};

use crate::{
    AdapterHost, Change, SnapshotManifest, StorageError, Store,
    interstack::{interstack_drifted, refresh_interstack},
    repository::{SOURCE_STATE_FILE, SourceState, source_state::SourceScan},
};

use super::engine_support::{
    AdapterFingerprints, adapter_fingerprints, capture_plan_fingerprints,
    confirm_adapter_fingerprints,
};
use super::execute::{ExecutionInputs, execute_analysis_plans_with_state};
use super::{PlanningInput, ScanExecutionError, ScanPlan, plan_scan};

/// An immutable manifest and source capture. It cannot advance a repository head.
pub struct PreparedScan {
    pub snapshot_id: String,
    pub changed: Vec<Change>,
    pub languages: Vec<String>,
    state: SourceState,
    observed: String,
    targeted: Option<Vec<PathBuf>>,
    save_stamps: bool,
    rehash_all: bool,
    fingerprints: AdapterFingerprints,
}

impl PreparedScan {
    /// Confirm the adapters used to plan reuse and produce this snapshot.
    pub fn confirm_frontends(&self, host: &AdapterHost) -> io::Result<()> {
        confirm_adapter_fingerprints(host, &self.fingerprints).map_err(io::Error::other)
    }

    /// Check the exact captured inputs just before the caller commits the pair.
    /// The stamp cache is disposable and only reusable for a matching source digest.
    pub fn confirm_inputs(&self, repository: &Path, root: &Path) -> io::Result<()> {
        let observed = match &self.targeted {
            Some(paths) => SourceState::scan_paths(repository, Some(&self.state), paths),
            None => SourceState::confirm(repository, &self.state, self.rehash_all),
        }
        .map_err(io::Error::other)?;
        if observed.state.state_digest != self.observed {
            return Err(io::Error::other(
                "source changed during analysis, retry arcana scan",
            ));
        }
        if self.save_stamps {
            let path =
                crate::config::verify_no_symlink_components(root, Path::new(SOURCE_STATE_FILE))?;
            self.state.save(&path).map_err(io::Error::other)?;
        }
        Ok(())
    }
}

/// The caller supplies the exact previous manifest through a selected store.
pub struct IndexBuilder<'a> {
    pub repository: &'a Path,
    pub host: &'a AdapterHost,
    pub store: &'a Store,
    pub enabled_languages: &'a [String],
}

impl IndexBuilder<'_> {
    fn base(
        &self,
        targeted: bool,
    ) -> Result<(Option<String>, SnapshotManifest, Option<SourceState>), ScanExecutionError> {
        let (id, manifest) = match self.store.current() {
            Ok((id, manifest)) => (Some(id), manifest),
            Err(StorageError::NoCurrentSnapshot) => (None, empty_manifest()),
            Err(error) => return Err(error.into()),
        };
        let state_path = crate::config::verify_no_symlink_components(
            self.store.root(),
            Path::new(SOURCE_STATE_FILE),
        )?;
        // Rediscover ambiguous manifests on first enabling Rust, even if a
        // watcher supplied only a few unrelated paths.
        let enabling_rust = targeted
            && manifest.language("rust").is_none()
            && crate::languages::language_enabled("rust", self.enabled_languages);
        let previous = SourceState::load(&state_path).filter(|state| {
            id.is_some()
                && !manifest.state_commit.is_empty()
                && state.state_digest == manifest.state_commit
                && !(enabling_rust && state.entries.keys().any(|p| p.ends_with("/Cargo.toml")))
        });
        Ok((id, manifest, previous))
    }

    pub fn stale(&self) -> Result<bool, ScanExecutionError> {
        let (id, manifest, previous) = self.base(false)?;
        if id.is_none() || interstack_drifted(&manifest) {
            return Ok(true);
        }
        let scan = SourceState::scan(self.repository, previous.as_ref())?;
        scan.validate_manifests(self.enabled_languages)?;
        if scan.state.state_digest != manifest.state_commit {
            return Ok(true);
        }
        let fingerprints = adapter_fingerprints(self.host, &manifest)?;
        Ok(self
            .incremental(manifest, &scan, fingerprints)?
            .needs_work())
    }

    /// An empty rebuild list forces a full rebuild. None permits incremental reuse.
    pub fn prepare(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: Option<&[String]>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<PreparedScan>, ScanExecutionError> {
        let (current, manifest, previous) = self.base(paths.is_some())?;
        if paths.is_some() && rebuild.is_some() {
            return Err(ScanExecutionError::new(
                "select either a path scan or a rebuild",
            ));
        }
        // Even with a missing or corrupt baseline, validate every notified
        // path before falling back to an inventory of the entire checkout.
        let mut scan = self.capture_source(paths, rebuild.is_some(), previous.as_ref())?;
        if cancelled() {
            return Ok(None);
        }
        scan.validate_manifests(self.enabled_languages)?;
        let observed = scan.state.state_digest.clone();
        let (mut plan, fingerprints) =
            self.plan_preparation(manifest, &scan, previous.as_ref(), rebuild)?;
        let language_names = plan.languages();
        let reuse =
            current.filter(|_| previous.is_some() && rebuild.is_none() && can_reuse(&plan, &scan));
        let save_stamps = reuse.is_none() || !scan.clean_against_previous;
        let snapshot_id = if let Some(id) = reuse {
            id
        } else {
            if rebuild.is_none()
                && let Some(base) = previous.as_ref()
            {
                self.reuse_python_extraction(&mut plan, &scan, base)?;
            }
            let Some(id) = self.prepare_candidate(
                plan,
                &mut scan,
                previous.as_ref().zip(rebuild),
                &fingerprints,
                cancelled,
            )?
            else {
                return Ok(None);
            };
            id
        };
        Ok(Some(PreparedScan {
            snapshot_id,
            changed: scan.changes,
            languages: language_names,
            state: scan.state,
            observed,
            targeted: paths
                .filter(|_| previous.is_some())
                .map(<[PathBuf]>::to_vec),
            save_stamps,
            rehash_all: rebuild.is_some(),
            fingerprints,
        }))
    }

    fn capture_source(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: bool,
        previous: Option<&SourceState>,
    ) -> Result<SourceScan, crate::RepositoryError> {
        match paths {
            Some(paths) => SourceState::scan_paths(self.repository, previous, paths),
            None if rebuild => SourceState::scan_rebuild(self.repository, previous),
            None => SourceState::scan(self.repository, previous),
        }
    }

    fn plan_preparation(
        &self,
        manifest: SnapshotManifest,
        scan: &SourceScan,
        previous: Option<&SourceState>,
        rebuild: Option<&[String]>,
    ) -> Result<(ScanPlan, AdapterFingerprints), ScanExecutionError> {
        let (plan, mut fingerprints) = if let Some(requested) = rebuild {
            // A selective rebuild leaves unselected adapters for a future scan.
            (
                self.forced(manifest, scan, previous, requested)?,
                AdapterFingerprints::new(),
            )
        } else {
            // Without an anchored source inventory no diff can prove reuse.
            let base = if previous.is_none() {
                empty_manifest()
            } else {
                manifest
            };
            let fingerprints = adapter_fingerprints(self.host, &base)?;
            (
                self.incremental(base, scan, fingerprints.clone())?,
                fingerprints,
            )
        };
        // Reuse the same observations for planning and execution. Reading a
        // changed helper again here could make old facts look reusable.
        fingerprints.retain(|language, _| {
            plan.manifest.language(language).is_some()
                || plan.analyses.iter().any(|item| &item.language == language)
        });
        capture_plan_fingerprints(self.host, &plan.analyses, &mut fingerprints)?;
        Ok((plan, fingerprints))
    }

    fn prepare_candidate(
        &self,
        plan: ScanPlan,
        scan: &mut SourceScan,
        rebuild: Option<(&SourceState, &[String])>,
        fingerprints: &AdapterFingerprints,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<String>, ScanExecutionError> {
        let temporary = self.store.root().join("tmp");
        crate::config::reject_symlink_path(&temporary)?;
        let Some((manifest, deferred_drops)) = execute_analysis_plans_with_state(
            self.store,
            self.host,
            self.repository,
            &temporary,
            plan.manifest,
            &plan.analyses,
            ExecutionInputs {
                source_state: Some(&scan.state),
                cancelled: Some(cancelled),
                fingerprints,
            },
        )?
        else {
            return Ok(None);
        };
        if cancelled() {
            return Ok(None);
        }
        if let Some((previous, requested)) = rebuild {
            // Deferral affects the next scan's inventory, not hashes of rebuilt facts.
            let deferred = super::rebuild::deferred_paths(&scan.changes, requested);
            scan.state.defer_paths(previous, &deferred);
        }
        self.finalize_direct_manifest(manifest, &scan.state, deferred_drops)
            .map(Some)
    }

    fn incremental(
        &self,
        manifest: SnapshotManifest,
        scan: &SourceScan,
        fingerprints: AdapterFingerprints,
    ) -> Result<ScanPlan, ScanExecutionError> {
        let input = PlanningInput {
            changes: scan.changes.clone(),
            present_languages: scan.present_languages.clone(),
            enabled_languages: self.enabled_languages.to_vec(),
            adapter_fingerprints: Some(fingerprints),
            python_project_config_unchanged: scan.pyproject_config_unchanged,
        };
        plan_scan(self.store, &manifest, &input).map_err(Into::into)
    }

    fn finalize_direct_manifest(
        &self,
        manifest: SnapshotManifest,
        state: &SourceState,
        deferred_drops: Vec<crate::Analysis>,
    ) -> Result<String, ScanExecutionError> {
        // Overlap bounded parallel deallocation of large fact streams with
        // interstack refresh and index preparation without leaking memory.
        std::thread::scope(|scope| {
            let drop_handle = (!deferred_drops.is_empty()).then(|| {
                scope.spawn(move || {
                    let started = crate::perf::start();
                    let count: u64 = deferred_drops.iter().map(|a| a.records.len() as u64).sum();
                    let mut all_records = Vec::new();
                    for analysis in deferred_drops {
                        all_records.extend(analysis.records);
                    }
                    if all_records.len() >= 65_536 {
                        let workers = std::thread::available_parallelism()
                            .map(usize::from)
                            .unwrap_or(1)
                            .clamp(1, 4);
                        let chunk_size = all_records.len().div_ceil(workers);
                        let mut chunks = Vec::with_capacity(workers);
                        while all_records.len() > chunk_size {
                            let split_at = all_records.len() - chunk_size;
                            chunks.push(all_records.split_off(split_at));
                        }
                        chunks.push(all_records);
                        std::thread::scope(|inner| {
                            for chunk in chunks {
                                inner.spawn(move || drop(chunk));
                            }
                        });
                    } else {
                        drop(all_records);
                    }
                    if let Some(started) = started {
                        crate::perf::emit(
                            "scan.drop_analysis",
                            started.elapsed(),
                            &[("records", count)],
                        );
                    }
                })
            });
            let (mut manifest, _) = refresh_interstack(self.store, self.repository, manifest)?;
            manifest.state_commit = state.state_digest.clone();
            let snapshot_id = self.store.prepare(&manifest)?;
            if let Some(handle) = drop_handle {
                let _ = handle.join();
            }
            Ok(snapshot_id)
        })
    }
}

fn can_reuse(plan: &ScanPlan, scan: &SourceScan) -> bool {
    !plan.needs_work() && scan.changes.is_empty() && !interstack_drifted(&plan.manifest)
}

pub(super) fn empty_manifest() -> SnapshotManifest {
    SnapshotManifest {
        version: crate::storage::SNAPSHOT_VERSION,
        state_commit: String::new(),
        languages: Some(Vec::new()),
    }
}
