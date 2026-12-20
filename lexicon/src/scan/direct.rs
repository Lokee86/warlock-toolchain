use std::path::{Path, PathBuf};

use crate::{
    AnalysisPlan, RecoveryOutcome, SnapshotManifest, StorageError,
    interstack::{interstack_drifted, refresh_interstack},
    repository::{SOURCE_STATE_FILE, SourceState, source_state::SourceScan},
};

use super::engine::ScanEngine;
use super::engine_support::adapter_fingerprints;
use super::execute::execute_analysis_plans_with_state;
use super::planner::prune_disabled_languages;
use super::rebuild::deferred_paths;
use super::{PlanningInput, ScanExecutionError, ScanOutcome, ScanPlan, ScanReport, plan_scan};

struct DirectBase {
    recovered: Option<String>,
    current_id: Option<String>,
    manifest: SnapshotManifest,
    verified_previous: Option<SourceState>,
}

fn reusable_snapshot(
    current_id: Option<String>,
    upgrading_state: bool,
    plan: &ScanPlan,
    scan: &SourceScan,
    state_path: &Path,
) -> Option<String> {
    let id = current_id?;
    if upgrading_state
        || plan.needs_work()
        || !scan.changes.is_empty()
        || interstack_drifted(&plan.manifest)
    {
        return None;
    }
    if !scan.clean_against_previous {
        // A failed stamp refresh only costs a rehash on the next scan.
        let _ = scan.state.save(state_path);
    }
    Some(id)
}

impl ScanEngine {
    fn direct_base(
        &self,
        state_path: &Path,
        targeted: bool,
    ) -> Result<DirectBase, ScanExecutionError> {
        let loaded_state = SourceState::load(state_path);
        let current_head = loaded_state
            .as_ref()
            .map(|state| state.state_digest.as_str());
        let recovered = match self.store.recover_pending(current_head)? {
            RecoveryOutcome::Published(id) => Some(id),
            RecoveryOutcome::NoPending | RecoveryOutcome::Discarded => None,
        };

        let (current_id, manifest) = match self.store.current() {
            Ok((id, manifest)) => (Some(id), manifest),
            Err(StorageError::NoCurrentSnapshot) => (
                None,
                SnapshotManifest {
                    version: crate::storage::SNAPSHOT_VERSION,
                    state_commit: String::new(),
                    languages: Some(Vec::new()),
                },
            ),
            Err(error) => return Err(error.into()),
        };

        // An inventory saved with Rust disabled can collapse distinct native
        // manifest names. Rediscover them before first publishing Rust facts,
        // even if the watcher only reported an unrelated path.
        let enabling_rust = targeted
            && manifest.language("rust").is_none()
            && crate::languages::language_enabled("rust", &self.enabled_languages);
        let verified_previous = loaded_state.filter(|state| {
            current_id.is_some()
                && !manifest.state_commit.is_empty()
                && state.state_digest == manifest.state_commit
                && !(enabling_rust && state.entries.keys().any(|p| p.ends_with("/Cargo.toml")))
        });

        Ok(DirectBase {
            recovered,
            current_id,
            manifest,
            verified_previous,
        })
    }

    pub(super) fn source_state_path(&self) -> PathBuf {
        self.store.root().join(SOURCE_STATE_FILE)
    }

    pub(super) fn direct_scan(
        &self,
        paths: Option<&[PathBuf]>,
    ) -> Result<ScanReport, ScanExecutionError> {
        match self.direct_scan_with_cancel(paths, &|| false)? {
            ScanOutcome::Completed(report) => Ok(report),
            ScanOutcome::Cancelled { .. } => unreachable!("unconditional scan"),
        }
    }

    pub(crate) fn direct_scan_with_cancel(
        &self,
        paths: Option<&[PathBuf]>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ScanOutcome, ScanExecutionError> {
        let scan_started = crate::perf::start();
        let lock_started = crate::perf::start();
        let _guard = self.store.lock()?;
        if let Some(lock_started) = lock_started {
            crate::perf::emit("scan.lock_wait", lock_started.elapsed(), &[]);
        }

        let state_path = self.source_state_path();
        let DirectBase {
            recovered,
            current_id,
            manifest,
            verified_previous,
        } = self.direct_base(&state_path, paths.is_some())?;
        let scan = match paths {
            Some(paths) => {
                SourceState::scan_paths(&self.repository, verified_previous.as_ref(), paths)?
            }
            None => SourceState::scan(&self.repository, verified_previous.as_ref())?,
        };

        if cancelled() {
            return Ok(ScanOutcome::Cancelled { recovered });
        }
        scan.validate_manifests(&self.enabled_languages)?;

        let upgrading_state = current_id.is_some() && verified_previous.is_none();
        let plan = self.plan_direct_refresh(manifest, &scan, upgrading_state)?;
        if let Some(id) = reusable_snapshot(current_id, upgrading_state, &plan, &scan, &state_path)
        {
            if let Some(scan_started) = scan_started {
                crate::perf::emit(
                    "scan.total",
                    scan_started.elapsed(),
                    &[("analysis_plans", 0), ("published", 0)],
                );
            }
            return Ok(ScanOutcome::Completed(ScanReport {
                changed: Vec::new(),
                languages: Vec::new(),
                snapshot_id: id,
            }));
        }

        Ok(self
            .publish_direct_scan(plan, scan, &state_path, cancelled, scan_started)?
            .map_or(ScanOutcome::Cancelled { recovered }, ScanOutcome::Completed))
    }

    fn publish_direct_scan(
        &self,
        plan: ScanPlan,
        scan: SourceScan,
        state_path: &Path,
        cancelled: &dyn Fn() -> bool,
        scan_started: Option<std::time::Instant>,
    ) -> Result<Option<ScanReport>, ScanExecutionError> {
        let languages = plan.languages();
        let analysis_plan_count = plan.analyses.len() as u64;
        let temporary = self.store.root().join("tmp");
        let analysis_started = crate::perf::start();
        let (manifest, deferred_drops) = execute_analysis_plans_with_state(
            &self.store,
            &self.host,
            &self.repository,
            &temporary,
            plan.manifest,
            &plan.analyses,
            Some(&scan.state),
        )?;
        if let Some(analysis_started) = analysis_started {
            crate::perf::emit(
                "scan.analysis",
                analysis_started.elapsed(),
                &[("analysis_plans", analysis_plan_count)],
            );
        }
        // Staged objects are immutable. Stop before finalization, never between
        // writing PENDING, saving the source state and publishing CURRENT.
        if cancelled() {
            return Ok(None);
        }
        let snapshot_id =
            self.finalize_direct_manifest(manifest, &scan.state, state_path, deferred_drops)?;
        if let Some(scan_started) = scan_started {
            crate::perf::emit(
                "scan.total",
                scan_started.elapsed(),
                &[("analysis_plans", analysis_plan_count), ("published", 1)],
            );
        }
        Ok(Some(ScanReport {
            changed: scan.changes,
            languages,
            snapshot_id,
        }))
    }

    fn plan_direct_refresh(
        &self,
        mut manifest: SnapshotManifest,
        scan: &SourceScan,
        upgrading_state: bool,
    ) -> Result<ScanPlan, ScanExecutionError> {
        // If we had an existing snapshot (e.g., upgraded from legacy .lexicon/repo) without a
        // matching source-state-v1, trigger a clean baseline refresh so source-state-v1 is anchored.
        if upgrading_state && manifest.state_commit != scan.state.state_digest {
            // No trustworthy diff exists. Replan every present language from the fresh inventory.
            manifest.languages = Some(Vec::new());
        }

        let planning_started = crate::perf::start();
        let fingerprints = adapter_fingerprints(&self.host, &manifest)?;
        let input = PlanningInput {
            changes: scan.changes.clone(),
            present_languages: scan.present_languages.clone(),
            enabled_languages: self.enabled_languages.clone(),
            adapter_fingerprints: Some(fingerprints),
            python_project_config_unchanged: scan.pyproject_config_unchanged,
        };
        let plan = plan_scan(&self.store, &manifest, &input)?;
        if let Some(planning_started) = planning_started {
            crate::perf::emit(
                "scan.planning",
                planning_started.elapsed(),
                &[
                    ("present_languages", input.present_languages.len() as u64),
                    ("analysis_plans", plan.analyses.len() as u64),
                    (
                        "full_analysis_plans",
                        plan.analyses.iter().filter(|a| a.full).count() as u64,
                    ),
                ],
            );
        }

        Ok(plan)
    }

    pub(super) fn direct_initialize_locked(&self) -> Result<ScanReport, ScanExecutionError> {
        let scan_started = crate::perf::start();
        let state_path = self.source_state_path();
        let loaded_state = SourceState::load(&state_path);
        match self
            .store
            .recover_pending(loaded_state.as_ref().map(|s| s.state_digest.as_str()))?
        {
            RecoveryOutcome::NoPending
            | RecoveryOutcome::Discarded
            | RecoveryOutcome::Published(_) => {}
        }

        let scan = SourceState::scan(&self.repository, loaded_state.as_ref())?;
        scan.validate_manifests(&self.enabled_languages)?;
        let languages = scan
            .present_languages
            .into_iter()
            .filter(|language| {
                crate::languages::language_enabled(language, &self.enabled_languages)
            })
            .collect::<Vec<_>>();
        let plans = languages
            .iter()
            .map(|language| AnalysisPlan {
                language: language.clone(),
                full: true,
                known_present: true,
                changed_files: Vec::new(),
                added_files: Vec::new(),
                removed_files: Vec::new(),
                context_files: Vec::new(),
            })
            .collect::<Vec<_>>();
        let manifest = SnapshotManifest {
            version: crate::storage::SNAPSHOT_VERSION,
            state_commit: String::new(),
            languages: Some(Vec::new()),
        };
        let temporary = self.store.root().join("tmp");
        let (manifest, deferred_drops) = execute_analysis_plans_with_state(
            &self.store,
            &self.host,
            &self.repository,
            &temporary,
            manifest,
            &plans,
            Some(&scan.state),
        )?;
        let snapshot_id =
            self.finalize_direct_manifest(manifest, &scan.state, &state_path, deferred_drops)?;
        if let Some(scan_started) = scan_started {
            crate::perf::emit(
                "scan.total",
                scan_started.elapsed(),
                &[("analysis_plans", plans.len() as u64), ("published", 1)],
            );
        }
        Ok(ScanReport {
            changed: Vec::new(),
            languages,
            snapshot_id,
        })
    }

    pub(super) fn direct_rebuild(
        &self,
        requested: &[String],
    ) -> Result<ScanReport, ScanExecutionError> {
        let scan_started = crate::perf::start();
        let _guard = self.store.lock()?;
        let state_path = self.source_state_path();
        let loaded_state = SourceState::load(&state_path);
        match self
            .store
            .recover_pending(loaded_state.as_ref().map(|s| s.state_digest.as_str()))?
        {
            RecoveryOutcome::NoPending
            | RecoveryOutcome::Discarded
            | RecoveryOutcome::Published(_) => {}
        }

        let manifest = match self.store.current() {
            Ok((_, manifest)) => manifest,
            Err(StorageError::NoCurrentSnapshot) => SnapshotManifest {
                version: crate::storage::SNAPSHOT_VERSION,
                state_commit: String::new(),
                languages: Some(Vec::new()),
            },
            Err(error) => return Err(error.into()),
        };
        let previous = loaded_state.filter(|state| state.state_digest == manifest.state_commit);
        let mut scan = SourceState::scan(&self.repository, previous.as_ref())?;
        scan.validate_manifests(&self.enabled_languages)?;
        let (manifest, _) = prune_disabled_languages(manifest, &self.enabled_languages);
        let languages = self.rebuild_languages(requested, &scan.present_languages)?;
        if let Some(previous) = &previous {
            scan.state
                .defer_paths(previous, &deferred_paths(&scan.changes, requested));
        } else if !requested.is_empty()
            && scan.state.state_digest != manifest.state_commit
            && manifest
                .languages
                .iter()
                .flatten()
                .any(|entry| entry.language != "interstack" && !languages.contains(&entry.language))
        {
            return Err(ScanExecutionError::new(
                "cannot preserve unselected changes without matching source state; run lexicon scan first",
            ));
        }
        let plans = languages
            .iter()
            .map(|language| AnalysisPlan {
                language: language.clone(),
                full: true,
                known_present: true,
                changed_files: Vec::new(),
                added_files: Vec::new(),
                removed_files: Vec::new(),
                context_files: Vec::new(),
            })
            .collect::<Vec<_>>();
        let temporary = self.store.root().join("tmp");
        let (manifest, deferred_drops) = execute_analysis_plans_with_state(
            &self.store,
            &self.host,
            &self.repository,
            &temporary,
            manifest,
            &plans,
            Some(&scan.state),
        )?;
        let snapshot_id =
            self.finalize_direct_manifest(manifest, &scan.state, &state_path, deferred_drops)?;
        if let Some(scan_started) = scan_started {
            crate::perf::emit(
                "scan.total",
                scan_started.elapsed(),
                &[("analysis_plans", plans.len() as u64), ("published", 1)],
            );
        }
        Ok(ScanReport {
            changed: scan.changes,
            languages,
            snapshot_id,
        })
    }

    fn finalize_direct_manifest(
        &self,
        manifest: SnapshotManifest,
        state: &SourceState,
        state_path: &Path,
        deferred_drops: Vec<crate::Analysis>,
    ) -> Result<String, ScanExecutionError> {
        // Overlap bounded parallel deallocation of large fact streams with
        // interstack refresh and publication without leaking memory.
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
            let (manifest, _) = refresh_interstack(&self.store, &self.repository, manifest)?;
            let snapshot_id = self.commit_direct_manifest(manifest, state, state_path)?;
            if let Some(handle) = drop_handle {
                let _ = handle.join();
            }
            Ok(snapshot_id)
        })
    }

    fn commit_direct_manifest(
        &self,
        manifest: SnapshotManifest,
        state: &SourceState,
        state_path: &Path,
    ) -> Result<String, ScanExecutionError> {
        let publication_started = crate::perf::start();
        let base = self
            .store
            .current()
            .map(|(_, current)| current.state_commit)
            .unwrap_or_default();
        let commit_required = base != state.state_digest;
        let transaction = self
            .store
            .begin_scan_publication(&manifest, &base, commit_required)?;
        state.save(state_path)?;
        let snapshot_id = self
            .store
            .finish_scan_publication(transaction, &state.state_digest)?;
        if let Some(publication_started) = publication_started {
            crate::perf::emit("scan.publication", publication_started.elapsed(), &[]);
        }
        Ok(snapshot_id)
    }
}
