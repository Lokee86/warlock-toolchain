use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use archivist_core::config::CoverageConfig;
use archivist_core::diagnostics::{ArchivistError, Diagnostic};

use crate::codemap::CodemapEntry;
use crate::reverse_index::ReverseIndex;

/// Workspace reverse-coverage gate: every `[workspace].members` directory in
/// `<repo_root>/<config.manifest>` must be referenced by at least one authored
/// code-map or component-routing entry. Emits `COV_UNMAPPED_BOUNDARY` errors
/// for unmapped members. A missing manifest disables the gate gracefully.
pub fn check_workspace_coverage(
    repo_root: &Path,
    entries: &[CodemapEntry],
    config: &CoverageConfig,
) -> Result<Vec<Diagnostic>, ArchivistError> {
    let manifest_path = repo_root.join(&config.manifest);
    let Ok(raw) = fs::read_to_string(&manifest_path) else {
        return Ok(Vec::new());
    };
    let document: toml::Value = toml::from_str(&raw).map_err(|err| {
        ArchivistError::InvalidConfig(format!("{}: {err}", manifest_path.display()))
    })?;
    let members = workspace_members(repo_root, &document);
    let ignored: BTreeSet<String> = config
        .ignore_members
        .iter()
        .map(|member| normalize_member(member))
        .collect();
    let index = ReverseIndex::build(entries);
    let mut diagnostics = Vec::new();
    for member in members {
        if ignored.contains(&member) || member_mapped(&index, &member) {
            continue;
        }
        diagnostics.push(
            Diagnostic::error(
                "COV_UNMAPPED_BOUNDARY",
                format!("workspace member `{member}` has no code-map or component-routing entry"),
            )
            .with_location(Path::new(&config.manifest), None),
        );
    }
    Ok(diagnostics)
}

fn workspace_members(repo_root: &Path, document: &toml::Value) -> Vec<String> {
    let Some(members) = document
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
    else {
        return Vec::new();
    };
    let excludes = workspace_excludes(document);
    let mut resolved = Vec::new();
    for member in members {
        let Some(raw) = member.as_str() else { continue };
        let member = normalize_member(raw);
        if !member.contains('*') && !member.contains('?') {
            resolved.push(member);
            continue;
        }
        // Expand a simple `dir/*` member glob; skip anything else unexpanded.
        if let Some(dir) = member.strip_suffix("/*") {
            let parent = repo_root.join(dir);
            if let Ok(read) = fs::read_dir(&parent) {
                let mut children: Vec<String> = read
                    .flatten()
                    .filter(|entry| entry.path().is_dir())
                    .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
                    .map(|name| normalize_member(&format!("{dir}/{name}")))
                    .collect();
                children.sort();
                resolved.extend(children);
            }
        }
    }
    resolved.retain(|member| !member_excluded(member, &excludes));
    resolved.sort();
    resolved.dedup();
    resolved
}

fn workspace_excludes(document: &toml::Value) -> Vec<String> {
    document
        .get("workspace")
        .and_then(|w| w.get("exclude"))
        .and_then(|e| e.as_array())
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry.as_str().map(normalize_member))
                .collect()
        })
        .unwrap_or_default()
}

fn member_excluded(member: &str, excludes: &[String]) -> bool {
    excludes.iter().any(|exclude| {
        if let Some(dir) = exclude.strip_suffix("/*") {
            member
                .strip_prefix(dir)
                .and_then(|rest| rest.strip_prefix('/'))
                .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
        } else {
            member == exclude
        }
    })
}

fn normalize_member(member: &str) -> String {
    member
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned()
}

fn member_mapped(index: &ReverseIndex, member: &str) -> bool {
    index.by_folder.keys().any(|folder| {
        let folder = folder.trim_end_matches('/');
        member == folder
            || member.starts_with(&format!("{folder}/"))
            || folder.starts_with(&format!("{member}/"))
    }) || index
        .by_file
        .keys()
        .any(|file| file.starts_with(&format!("{member}/")))
}
