use std::collections::BTreeMap;

use crate::languages::{for_path, language_enabled, path_evidence};

use super::{AnalysisPlan, Change, PlanningInput};

/// Languages whose adapters can replace per-file facts on file additions,
/// deletions, and renames without a full-language rebuild.
pub(super) const SCOPED_STRUCTURAL_LANGUAGES: &[&str] =
    &["python", "rust", "blood", "go", "typescript", "javascript"];

fn supports_incremental_structural(language: &str) -> bool {
    SCOPED_STRUCTURAL_LANGUAGES.contains(&language)
}

pub(super) fn add_change_plans(plans: &mut BTreeMap<String, AnalysisPlan>, input: &PlanningInput) {
    for change in &input.changes {
        let status = change.status.trim();
        let Some(kind) = status.as_bytes().first().copied() else {
            continue;
        };
        match kind {
            b'M' => add_incremental_path(plans, &change.new, false, input),
            b'A' => add_incremental_path(plans, &change.new, true, input),
            b'R' => add_rename(plans, &change.old, &change.new, input),
            b'D' => add_deleted_path(plans, &change.old, input),
            _ => add_structural_paths(plans, change, input),
        }
    }
}

fn add_deleted_path(plans: &mut BTreeMap<String, AnalysisPlan>, path: &str, input: &PlanningInput) {
    for input_path in path_evidence(path) {
        let language = input_path.adapter;
        if !language_enabled(&language, &input.enabled_languages) {
            continue;
        }
        let plan = ensure_plan(plans, language.clone());
        if !input_path.configuration && supports_incremental_structural(&language) {
            plan.removed_files.push(path.to_owned());
        } else {
            plan.full = true;
        }
    }
}

fn add_incremental_path(
    plans: &mut BTreeMap<String, AnalysisPlan>,
    path: &str,
    added: bool,
    input: &PlanningInput,
) {
    for input_path in path_evidence(path) {
        let language = input_path.adapter;
        if !language_enabled(&language, &input.enabled_languages) {
            continue;
        }
        if input_path.configuration {
            if !added
                && language == "python"
                && path.replace('\\', "/") == "pyproject.toml"
                && input.python_project_config_unchanged
            {
                continue;
            }
            ensure_plan(plans, language).full = true;
            continue;
        }
        let plan = ensure_plan(plans, language.clone());
        if added && !supports_incremental_structural(&language) {
            plan.full = true;
        } else if added {
            plan.added_files.push(path.to_owned());
        } else {
            plan.changed_files.push(path.to_owned());
        }
    }
}

fn add_rename(
    plans: &mut BTreeMap<String, AnalysisPlan>,
    old_path: &str,
    new_path: &str,
    input: &PlanningInput,
) {
    let mut languages = BTreeMap::new();
    for path in [old_path, new_path] {
        for evidence in path_evidence(path) {
            let pair = languages.entry(evidence.adapter).or_insert(0);
            if evidence.source && !evidence.configuration {
                *pair += 1;
            }
        }
    }
    for (language, source_count) in languages {
        if !language_enabled(&language, &input.enabled_languages) {
            continue;
        }
        let plan = ensure_plan(plans, language.clone());
        if source_count == 2 && supports_incremental_structural(&language) {
            plan.removed_files.push(old_path.to_owned());
            plan.added_files.push(new_path.to_owned());
        } else {
            plan.full = true;
        }
    }
}

fn add_structural_paths(
    plans: &mut BTreeMap<String, AnalysisPlan>,
    change: &Change,
    input: &PlanningInput,
) {
    for path in [&change.new, &change.old] {
        if path.is_empty() {
            continue;
        }
        for language in for_path(path) {
            if language_enabled(&language, &input.enabled_languages) {
                ensure_plan(plans, language).full = true;
            }
        }
    }
}

fn ensure_plan(plans: &mut BTreeMap<String, AnalysisPlan>, language: String) -> &mut AnalysisPlan {
    plans
        .entry(language.clone())
        .or_insert_with(|| incremental_plan(language))
}

fn incremental_plan(language: String) -> AnalysisPlan {
    AnalysisPlan {
        language,
        full: false,
        known_present: false,
        changed_files: Vec::new(),
        added_files: Vec::new(),
        removed_files: Vec::new(),
        context_files: Vec::new(),
    }
}

#[cfg(test)]
#[path = "planner_changes_tests.rs"]
mod tests;
