use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, ScopedJoinHandle};
use std::time::Duration;

use crate::config::ANALYSIS_CONFIG_ID;
use crate::repository::SourceState;
use crate::{AdapterHost, Analysis, LanguageEntry, SnapshotManifest, Store, build_analysis_scope};

use super::analysis_run::{request_for_plan, retry_full, run_analysis};
use super::engine_support::{
    AdapterFingerprints, capture_plan_fingerprints, confirm_adapter_fingerprints,
};
use super::execution::execution_plan_from_counts;
use super::sources::{language_present, language_sources, selected_sources};
use super::{
    AnalysisPlan, ExecutionBudget, LanguageResult, ScanExecutionError, assemble_manifest,
    execution_plan,
};

#[derive(Clone, Copy)]
struct WorkerControl<'a> {
    source_state: Option<&'a SourceState>,
    cancelled: &'a (dyn Fn() -> bool + Sync),
    fingerprint: &'a str,
}

pub(super) struct ExecutionInputs<'a> {
    pub(super) source_state: Option<&'a SourceState>,
    pub(super) cancelled: Option<&'a dyn Fn() -> bool>,
    pub(super) fingerprints: &'a AdapterFingerprints,
}

pub(super) fn execute_analysis_plans_with_state(
    store: &Store,
    host: &AdapterHost,
    source_root: &Path,
    temporary_root: &Path,
    manifest: SnapshotManifest,
    plans: &[AnalysisPlan],
    inputs: ExecutionInputs<'_>,
) -> Result<Option<(SnapshotManifest, Vec<Analysis>)>, ScanExecutionError> {
    fs::create_dir_all(temporary_root)?;
    let source_state = inputs.source_state;
    let prepared = prepare_execution(source_root, plans, source_state)?;
    let capacity = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let budget = ExecutionBudget::new(capacity);

    let stopped = AtomicBool::new(false);
    let cancelled = || stopped.load(Ordering::Relaxed);
    let results = thread::scope(|scope| {
        let mut handles = Vec::with_capacity(prepared.len());
        for (plan, execution) in prepared {
            let previous = &manifest;
            let budget = &budget;
            let control = WorkerControl {
                source_state,
                cancelled: &cancelled,
                fingerprint: &inputs.fingerprints[&plan.language],
            };
            handles.push(scope.spawn(move || {
                let _permit = budget.acquire(execution.reserved_weight);
                execute_plan(
                    store,
                    host,
                    source_root,
                    temporary_root,
                    previous,
                    &plan,
                    &execution,
                    control,
                )
            }));
        }
        if let Some(cancelled) = inputs.cancelled {
            wait_for_workers(&handles, cancelled, &stopped);
        }
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .map_err(|_| ScanExecutionError::new("analysis worker panicked"))?
            })
            .collect::<Result<Vec<_>, _>>()
    });
    if stopped.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let results = results?;

    let mut language_results = Vec::with_capacity(results.len());
    let mut deferred_drops = Vec::new();
    for (result, deferred) in results {
        language_results.push(result);
        deferred_drops.extend(deferred);
    }
    let manifest =
        assemble_manifest(manifest, language_results).map_err(ScanExecutionError::from)?;
    Ok(Some((manifest, deferred_drops)))
}

fn prepare_execution(
    source_root: &Path,
    plans: &[AnalysisPlan],
    source_state: Option<&SourceState>,
) -> std::io::Result<Vec<(AnalysisPlan, super::ExecutionPlan)>> {
    let started = crate::perf::start();
    let prepared = plans
        .iter()
        .map(|plan| {
            let mut plan = plan.clone();
            apply_source_guards(source_root, &mut plan);
            let execution = if plan.full
                && let Some(state) = source_state
            {
                let hashes = state.language_hashes(&plan.language);
                let bytes = hashes.values().map(|(_, size)| *size).sum();
                execution_plan_from_counts(&plan, hashes.len(), bytes)
            } else {
                execution_plan(source_root, &plan)?
            };
            Ok((plan, execution))
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    if let Some(started) = started {
        crate::perf::emit(
            "scan.execution_plan",
            started.elapsed(),
            &[("plans", prepared.len() as u64)],
        );
    }
    Ok(prepared)
}

fn wait_for_workers<T>(
    handles: &[ScopedJoinHandle<'_, T>],
    cancelled: &dyn Fn() -> bool,
    stopped: &AtomicBool,
) {
    // Call user code on the coordinating thread. Workers observe one latched
    // signal, so callers can keep using callbacks that are not Sync.
    while handles.iter().any(|handle| !handle.is_finished()) {
        if cancelled() {
            stopped.store(true, Ordering::Relaxed);
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

pub fn execute_analysis_plans(
    store: &Store,
    host: &AdapterHost,
    source_root: &Path,
    temporary_root: &Path,
    manifest: SnapshotManifest,
    plans: &[AnalysisPlan],
) -> Result<SnapshotManifest, ScanExecutionError> {
    let mut fingerprints = AdapterFingerprints::new();
    capture_plan_fingerprints(host, plans, &mut fingerprints)?;
    let Some((manifest, deferred)) = execute_analysis_plans_with_state(
        store,
        host,
        source_root,
        temporary_root,
        manifest,
        plans,
        ExecutionInputs {
            source_state: None,
            cancelled: None,
            fingerprints: &fingerprints,
        },
    )?
    else {
        unreachable!("no cancellation callback was supplied");
    };
    drop(deferred);
    confirm_adapter_fingerprints(host, &fingerprints)?;
    Ok(manifest)
}

#[allow(clippy::too_many_arguments)]
fn execute_plan(
    store: &Store,
    host: &AdapterHost,
    source_root: &Path,
    temporary_root: &Path,
    manifest: &SnapshotManifest,
    plan: &AnalysisPlan,
    execution: &super::ExecutionPlan,
    control: WorkerControl<'_>,
) -> Result<(LanguageResult, Vec<Analysis>), ScanExecutionError> {
    if (control.cancelled)() {
        return Err(ScanExecutionError::new("adapter cancelled"));
    }
    // A second discovery must not turn a planned edit into a language removal.
    if !plan.known_present
        && plan.changed_files.is_empty()
        && plan.context_files.is_empty()
        && !language_present(source_root, &plan.language)?
    {
        return Ok((
            LanguageResult {
                language: plan.language.clone(),
                entry: None,
            },
            Vec::new(),
        ));
    }

    let scope_started = crate::perf::start();
    let repository = stage_scope(source_root, temporary_root, plan)?;
    if let Some(scope_started) = scope_started {
        crate::perf::emit(
            "scan.scope_construction",
            scope_started.elapsed(),
            &[
                ("full", u64::from(plan.full)),
                ("context_files", plan.context_files.len() as u64),
            ],
        );
    }
    let request = request_for_plan(plan, execution, repository);

    let (entry, deferred) = if plan.full {
        let analysis = run_analysis(host, &request, control.cancelled)?;
        let entry = apply_full(
            store,
            control.fingerprint,
            source_root,
            &plan.language,
            &analysis,
            control.source_state,
        )?;
        (entry, vec![analysis])
    } else {
        execute_incremental(store, host, source_root, manifest, plan, &request, control)?
    };
    Ok((
        LanguageResult {
            language: plan.language.clone(),
            entry: Some(entry),
        },
        deferred,
    ))
}

fn stage_scope(
    source_root: &Path,
    temporary_root: &Path,
    plan: &AnalysisPlan,
) -> Result<PathBuf, ScanExecutionError> {
    if plan.full {
        return Ok(source_root.to_path_buf());
    }
    let planned = plan.changed_files.iter().chain(&plan.context_files);
    let mut context: BTreeSet<String> = planned.clone().cloned().collect();
    expand_language_context(source_root, plan, &mut context)?;
    let context = context.into_iter().collect::<Vec<_>>();
    let scope = build_analysis_scope(
        source_root,
        &temporary_root.join("scopes"),
        &plan.language,
        &context,
    )?;
    // Ignore rules or files can change after planning. Reject an incomplete
    // scope before an adapter can replace facts for an omitted input.
    for path in planned {
        if !scope.join(path).is_file() {
            return Err(ScanExecutionError::new(format!(
                "planned file {path:?} missing from {} scope. Check .lexiconignore and retry the scan",
                plan.language
            )));
        }
    }
    Ok(scope)
}

fn execute_incremental(
    store: &Store,
    host: &AdapterHost,
    source_root: &Path,
    manifest: &SnapshotManifest,
    plan: &AnalysisPlan,
    request: &crate::AdapterRequest,
    control: WorkerControl<'_>,
) -> Result<(LanguageEntry, Vec<Analysis>), ScanExecutionError> {
    let scoped_error = match run_analysis(host, request, control.cancelled) {
        Ok(analysis) => {
            if let Some((entry, analysis)) = try_incremental(
                store,
                control.fingerprint,
                source_root,
                manifest,
                plan,
                analysis,
            )? {
                return Ok((entry, vec![analysis]));
            }
            None
        }
        Err(scoped) => {
            if (control.cancelled)() {
                return Err(scoped);
            }
            if crate::perf::enabled() {
                eprintln!(
                    "[lexicon-perf] scoped_fallback language={} reason={scoped}",
                    request.language
                );
            }
            Some(scoped)
        }
    };
    let full = retry_full(
        host,
        request,
        source_root,
        scoped_error.as_ref(),
        control.cancelled,
    )?;
    let entry = apply_full(
        store,
        control.fingerprint,
        source_root,
        &plan.language,
        &full,
        control.source_state,
    )?;
    Ok((entry, vec![full]))
}

fn try_incremental(
    store: &Store,
    fingerprint: &str,
    source_root: &Path,
    manifest: &SnapshotManifest,
    plan: &AnalysisPlan,
    analysis: Analysis,
) -> Result<Option<(LanguageEntry, Analysis)>, ScanExecutionError> {
    if !analysis.is_incremental() {
        return Ok(None);
    }
    let effective_changed: Vec<String> = analysis
        .header
        .changed_files
        .clone()
        .unwrap_or_else(|| plan.changed_files.clone());
    if store.requires_full_analysis(&plan.language, &effective_changed, &analysis)? {
        return Ok(None);
    }
    let Some(previous) = manifest.language(&plan.language) else {
        return Ok(None);
    };
    let sources = selected_sources(source_root, &effective_changed)?;
    let storage_started = if plan.language == "go" {
        crate::perf::start()
    } else {
        None
    };
    let replace_shared = analysis.header.shared_complete.unwrap_or(false);
    let materialize_started = crate::perf::start();
    let result = store.build_incremental_language(
        previous,
        &analysis,
        &sources,
        ANALYSIS_CONFIG_ID,
        fingerprint,
        &effective_changed,
        &plan.removed_files,
        replace_shared,
    );
    if let Some(materialize_started) = materialize_started {
        crate::perf::emit(
            "scan.materialize_incremental",
            materialize_started.elapsed(),
            &[
                ("changed_files", effective_changed.len() as u64),
                ("removed_files", plan.removed_files.len() as u64),
                ("shared_replacement", u64::from(replace_shared)),
                ("failed", u64::from(result.is_err())),
            ],
        );
    }
    if let Some(storage_started) = storage_started {
        crate::perf::emit(
            "go.final_serialization_storage",
            storage_started.elapsed(),
            &[("final_fact_count", analysis.records.len() as u64)],
        );
    }
    match result {
        Err(crate::StorageError::UnsafeIndexDelta(_)) => Ok(None),
        other => other
            .map(|entry| Some((entry, analysis)))
            .map_err(ScanExecutionError::from),
    }
}

fn apply_full(
    store: &Store,
    fingerprint: &str,
    source_root: &Path,
    language: &str,
    analysis: &Analysis,
    source_state: Option<&SourceState>,
) -> Result<LanguageEntry, ScanExecutionError> {
    let storage_started = if language == "go" {
        crate::perf::start()
    } else {
        None
    };
    let (result, source_count) = if let Some(state) = source_state {
        let hashes = state.language_hashes(language);
        let count = hashes.len() as u64;
        let materialize_started = crate::perf::start();
        let result = store.build_full_language_with_hashes(
            analysis,
            &hashes,
            language,
            ANALYSIS_CONFIG_ID,
            fingerprint,
        );
        if let Some(materialize_started) = materialize_started {
            crate::perf::emit(
                "scan.materialize_full",
                materialize_started.elapsed(),
                &[
                    ("source_files", count),
                    ("fact_records", analysis.records.len() as u64),
                    ("failed", u64::from(result.is_err())),
                ],
            );
        }
        (result, count)
    } else {
        let sources_started = crate::perf::start();
        let sources = language_sources(source_root, language)?;
        let count = sources.len() as u64;
        if let Some(started) = sources_started {
            crate::perf::emit(
                "scan.language_sources",
                started.elapsed(),
                &[("source_files", count)],
            );
        }
        let materialize_started = crate::perf::start();
        let result = store.build_full_language(
            analysis,
            &sources,
            language,
            ANALYSIS_CONFIG_ID,
            fingerprint,
        );
        if let Some(materialize_started) = materialize_started {
            crate::perf::emit(
                "scan.materialize_full",
                materialize_started.elapsed(),
                &[
                    ("source_files", count),
                    ("fact_records", analysis.records.len() as u64),
                    ("failed", u64::from(result.is_err())),
                ],
            );
        }
        (result, count)
    };
    let _ = source_count;
    if let Some(storage_started) = storage_started {
        crate::perf::emit(
            "go.final_serialization_storage",
            storage_started.elapsed(),
            &[("final_fact_count", analysis.records.len() as u64)],
        );
    }
    result.map_err(ScanExecutionError::from)
}

/// Language-specific context expansion: local imports of changed files must
/// be staged into the scoped repository so scoped adapters can re-derive
/// resolved edges (`python_scope`/`script_scope` walks).
fn expand_language_context(
    source_root: &Path,
    plan: &AnalysisPlan,
    context: &mut BTreeSet<String>,
) -> Result<(), ScanExecutionError> {
    if plan.changed_files.is_empty() {
        return Ok(());
    }
    if plan.language == "python" {
        context.extend(super::python_scope::changed_context(
            source_root,
            &plan.changed_files,
        )?);
    }
    if matches!(plan.language.as_str(), "typescript" | "javascript") {
        context.extend(super::script_scope::changed_context(
            source_root,
            &plan.changed_files,
        )?);
    }
    Ok(())
}

/// Source-content guards the dependency index cannot see: a Go `interface`
/// declaration in an added file reshapes cross-package `implements` edges,
/// and tsconfig `paths`/`package.json#imports` aliases make any added
/// TypeScript/JavaScript file a potential unresolved-alias target.
fn apply_source_guards(source_root: &Path, plan: &mut AnalysisPlan) {
    if plan.full || plan.added_files.is_empty() {
        return;
    }
    let requires_full = match plan.language.as_str() {
        "go" => added_go_files_declare_interface(source_root, &plan.added_files),
        "typescript" | "javascript" => super::script_scope::has_import_aliases(source_root),
        _ => false,
    };
    if requires_full {
        plan.full = true;
        plan.changed_files.clear();
        plan.added_files.clear();
        plan.removed_files.clear();
        plan.context_files.clear();
    }
}

fn added_go_files_declare_interface(source_root: &Path, added: &[String]) -> bool {
    added.iter().any(|path| {
        path.ends_with(".go")
            && fs::read_to_string(source_root.join(path.split('/').collect::<std::path::PathBuf>()))
                .map(|text| go_declares_interface(&text))
                .unwrap_or(false)
    })
}

/// Word-boundary `interface` scan over comment- and string-stripped Go
/// source; over-matching only forces a full scan, never a wrong snapshot.
fn go_declares_interface(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if let Some(next) = skip_go_non_code(bytes, index) {
            index = next;
            continue;
        }
        if bytes[index..].starts_with(b"interface")
            && !ident_byte(index.checked_sub(1).map(|i| bytes[i]))
            && !ident_byte(bytes.get(index + 9).copied())
        {
            return true;
        }
        index += 1;
    }
    false
}

/// Skip a `//`/`/* */` comment or a quoted/raw string starting at `index`;
/// `None` when `index` is regular code.
fn skip_go_non_code(bytes: &[u8], index: usize) -> Option<usize> {
    match bytes[index] {
        b'/' if bytes.get(index + 1) == Some(&b'/') => {
            let mut end = index;
            while end < bytes.len() && bytes[end] != b'\n' {
                end += 1;
            }
            Some(end)
        }
        b'/' if bytes.get(index + 1) == Some(&b'*') => {
            let mut end = index + 2;
            while end + 1 < bytes.len() && !(bytes[end] == b'*' && bytes[end + 1] == b'/') {
                end += 1;
            }
            Some((end + 2).min(bytes.len()))
        }
        b'"' | b'`' => {
            let quote = bytes[index];
            let mut end = index + 1;
            while end < bytes.len() && bytes[end] != quote {
                end += usize::from(quote == b'"' && bytes[end] == b'\\') + 1;
            }
            Some(end + 1)
        }
        _ => None,
    }
}

fn ident_byte(byte: Option<u8>) -> bool {
    byte.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
}
