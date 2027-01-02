use std::collections::{BTreeMap, BTreeSet};

use crate::languages::language_enabled;
use crate::{SnapshotManifest, StorageError, Store};

use super::planner_changes::add_change_plans;
use super::{AnalysisPlan, PlanningInput, ScanPlan};

pub fn plan_scan(
    store: &Store,
    manifest: &SnapshotManifest,
    input: &PlanningInput,
) -> Result<ScanPlan, StorageError> {
    let (manifest, pruned_disabled_languages) =
        prune_disabled_languages(manifest.clone(), &input.enabled_languages);
    let mut plans = BTreeMap::<String, AnalysisPlan>::new();

    for language in snapshot_drift_languages(&manifest, input) {
        plans.insert(language.clone(), full_plan(language));
    }
    for language in adapter_drift_languages(&manifest, input)? {
        plans.insert(language.clone(), full_plan(language));
    }
    add_change_plans(&mut plans, input);

    let mut analyses = Vec::with_capacity(plans.len());
    for (_, mut plan) in plans {
        if !plan.full {
            plan_incremental_scope(store, &manifest, &mut plan)?;
        }
        if plan.full {
            plan.changed_files.clear();
            plan.added_files.clear();
            plan.removed_files.clear();
            plan.context_files.clear();
        }
        analyses.push(plan);
    }

    Ok(ScanPlan {
        manifest,
        analyses,
        pruned_disabled_languages,
    })
}

pub(super) fn prune_disabled_languages(
    mut manifest: SnapshotManifest,
    enabled: &[String],
) -> (SnapshotManifest, bool) {
    let languages: Vec<String> = manifest
        .languages
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|entry| entry.language.clone())
        .collect();
    let mut pruned = false;
    for language in languages {
        if language == "interstack" || language_enabled(&language, enabled) {
            continue;
        }
        manifest = manifest.without_language(&language);
        pruned = true;
    }
    (manifest, pruned)
}

fn snapshot_drift_languages(manifest: &SnapshotManifest, input: &PlanningInput) -> Vec<String> {
    let required: BTreeSet<String> = input
        .present_languages
        .iter()
        .filter(|language| language_enabled(language, &input.enabled_languages))
        .cloned()
        .collect();
    let present: BTreeSet<String> = manifest
        .languages
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.language != "interstack")
        .map(|entry| entry.language.clone())
        .collect();

    required.symmetric_difference(&present).cloned().collect()
}

fn adapter_drift_languages(
    manifest: &SnapshotManifest,
    input: &PlanningInput,
) -> Result<Vec<String>, StorageError> {
    let Some(fingerprints) = input.adapter_fingerprints.as_ref() else {
        return Ok(Vec::new());
    };
    let mut drift = Vec::new();
    for entry in manifest.languages.as_deref().unwrap_or_default() {
        if entry.language == "interstack" {
            continue;
        }
        let fingerprint = fingerprints.get(&entry.language).ok_or_else(|| {
            StorageError::Materialization(format!(
                "missing adapter fingerprint for {:?}",
                entry.language
            ))
        })?;
        if fingerprint != &entry.adapter_fingerprint {
            drift.push(entry.language.clone());
        }
    }
    drift.sort();
    Ok(drift)
}

fn full_plan(language: String) -> AnalysisPlan {
    AnalysisPlan {
        language,
        full: true,
        known_present: false,
        changed_files: Vec::new(),
        added_files: Vec::new(),
        removed_files: Vec::new(),
        context_files: Vec::new(),
    }
}

/// Compute the dependency-index scope for a partial-language plan and apply
/// it to `plan.changed_files`/`added_files`/`removed_files`/`context_files`;
/// sets `plan.full` when the scope is not provably safe.
fn plan_incremental_scope(
    store: &Store,
    manifest: &SnapshotManifest,
    plan: &mut AnalysisPlan,
) -> Result<(), StorageError> {
    let Some(language) = manifest.language(&plan.language) else {
        plan.full = true;
        return Ok(());
    };
    let removed = unique_sorted(&plan.removed_files);
    let mut roots = plan.changed_files.clone();
    roots.extend(removed.iter().cloned());
    let added = unique_sorted(&plan.added_files);
    if plan.language == "python" && python_import_competition(language, &added, &removed) {
        plan.full = true;
        return Ok(());
    }
    if plan.language == "go" {
        // Every `.go` file in a directory is one package: expand the roots
        // to surviving same-package siblings so package-node ownership,
        // cross-file unqualified references, and reverse dependents stay
        // accurate when any sibling file changes.
        expand_go_siblings(manifest, &mut roots, &added, &removed);
        // `go-semantic` does not record `missing-target` for import paths
        // whose package directory did not exist, so a brand-new package
        // directory could silently satisfy unrecorded imports; fail closed.
        if go_addition_opens_package(manifest, &added) {
            plan.full = true;
            return Ok(());
        }
    }
    if matches!(plan.language.as_str(), "typescript" | "javascript") {
        // An added `util.ts` shadows a surviving `util/index.*` or a
        // same-stem sibling like `util.js`: pull the shadowed file into
        // roots so its importers re-resolve through emit.
        expand_script_shadowed_roots(manifest, &plan.language, &mut roots, &added);
    }
    let roots = unique_sorted(&roots);
    let scope_started = crate::perf::start();
    let scope = store.incremental_scope_with_additions(&plan.language, &roots, &added);
    if let Some(scope_started) = scope_started {
        // Explicit diagnostics distinguish a legitimate full-scope decision
        // from invalid topology or failed legacy migration.
        let reason = match &scope {
            Ok(scope) if scope.full_required => 1,
            Ok(_) => 0,
            Err(StorageError::Verification(_) | StorageError::InvalidId(_)) => 2,
            Err(_) => 3,
        };
        crate::perf::emit(
            "scan.planner_dependency_lookup",
            scope_started.elapsed(),
            &[
                ("roots", roots.len() as u64),
                ("additions", added.len() as u64),
                ("full_fallback", u64::from(reason != 0)),
                ("fallback_reason", reason),
            ],
        );
    }
    let scope = scope?;
    if scope.full_required {
        plan.full = true;
        return Ok(());
    }
    let mut changed = scope.emit;
    changed.extend(added.iter().cloned());
    plan.changed_files = without_paths(unique_sorted(&changed), &removed);
    plan.added_files = added.clone();
    plan.removed_files = removed.clone();
    let mut context = scope.context;
    context.extend(added);
    plan.context_files = without_paths(unique_sorted(&context), &removed);
    Ok(())
}

// An initializer or a competing suffix can change bindings that were
// previously resolved, so they have no unresolved-candidate lookup key.
fn python_import_competition(
    language: &crate::LanguageEntry,
    added: &[String],
    removed: &[String],
) -> bool {
    let mut changed = BTreeSet::new();
    for path in added.iter().chain(removed) {
        if path == "__init__.py" || path.ends_with("/__init__.py") {
            return true;
        }
        changed.insert(python_module_leaf(path, &language.repository));
    }
    !changed.is_empty()
        && language.files.iter().flatten().any(|file| {
            changed.contains(python_module_leaf(&file.path, &language.repository))
                && removed.binary_search(&file.path).is_err()
        })
}

// `tools.py` and `src/tools/__init__.py` both match `import tools`.
fn python_module_leaf<'a>(path: &'a str, repository: &'a str) -> &'a str {
    let module = match path {
        "__init__.py" => repository,
        _ => path
            .strip_suffix("/__init__.py")
            .or_else(|| path.strip_suffix(".py"))
            .unwrap_or(path),
    };
    module.rsplit(['/', '.']).next().unwrap_or(module)
}

/// Whether any added `.go` file opens a package directory that held no
/// `.go` file in the previous snapshot. A directory whose last file was
/// renamed or deleted in the same change still counts as an existing
/// package.
fn go_addition_opens_package(manifest: &SnapshotManifest, added: &[String]) -> bool {
    let added_dirs: BTreeSet<&str> = added
        .iter()
        .filter(|path| path.ends_with(".go"))
        .map(|path| {
            path.rsplit_once('/')
                .map(|(parent, _)| parent)
                .unwrap_or_default()
        })
        .collect();
    if added_dirs.is_empty() {
        return false;
    }
    let mut existing_dirs = BTreeSet::new();
    if let Some(entry) = manifest.language("go") {
        for file in entry.files.as_deref().unwrap_or_default() {
            if !file.path.ends_with(".go") {
                continue;
            }
            existing_dirs.insert(
                file.path
                    .rsplit_once('/')
                    .map(|(parent, _)| parent)
                    .unwrap_or_default(),
            );
        }
    }
    added_dirs
        .into_iter()
        .any(|dir| !existing_dirs.contains(dir))
}

/// An added TypeScript/JavaScript file shadows a surviving same-stem file:
/// `util.ts` hides `util/index.*` (and a `util.js` sibling) from relative
/// resolution, so the shadowed file and its reverse dependents must re-emit.
fn expand_script_shadowed_roots(
    manifest: &SnapshotManifest,
    language: &str,
    roots: &mut Vec<String>,
    added: &[String],
) {
    const EXTENSIONS: &[&str] = &[
        ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".svelte",
    ];
    let stems: BTreeSet<String> = added
        .iter()
        .filter_map(|path| EXTENSIONS.iter().find_map(|ext| path.strip_suffix(ext)))
        .map(str::to_owned)
        .collect();
    if stems.is_empty() {
        return;
    }
    let Some(entry) = manifest.language(language) else {
        return;
    };
    for file in entry.files.as_deref().unwrap_or_default() {
        let shadowed = stems.iter().any(|stem| {
            EXTENSIONS
                .iter()
                .any(|ext| file.path == format!("{stem}/index{ext}"))
                || EXTENSIONS
                    .iter()
                    .any(|ext| file.path == format!("{stem}{ext}"))
        });
        if shadowed {
            roots.push(file.path.clone());
        }
    }
}

fn expand_go_siblings(
    manifest: &SnapshotManifest,
    roots: &mut Vec<String>,
    added: &[String],
    removed: &[String],
) {
    let mut directories = BTreeSet::new();
    for path in roots.iter().chain(added) {
        if let Some(parent) = path.rsplit_once('/').map(|(parent, _)| parent) {
            directories.insert(parent.to_owned());
        } else {
            directories.insert(String::new());
        }
    }
    if directories.is_empty() {
        return;
    }
    let removed: BTreeSet<&str> = removed.iter().map(String::as_str).collect();
    if let Some(entry) = manifest.language("go") {
        for file in entry.files.as_deref().unwrap_or_default() {
            if removed.contains(file.path.as_str()) || !file.path.ends_with(".go") {
                continue;
            }
            let parent = file
                .path
                .rsplit_once('/')
                .map(|(parent, _)| parent)
                .unwrap_or_default();
            if directories.contains(parent) {
                roots.push(file.path.clone());
            }
        }
    }
}

pub(super) fn unique_sorted(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|path| !path.is_empty())
        .map(|path| path.replace('\\', "/"))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn without_paths(paths: Vec<String>, removed: &[String]) -> Vec<String> {
    if removed.is_empty() {
        return paths;
    }
    let removed: BTreeSet<&str> = removed.iter().map(String::as_str).collect();
    paths
        .into_iter()
        .filter(|path| !removed.contains(path.as_str()))
        .collect()
}
