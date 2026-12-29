use std::path::Path;

use arcana_index::SnapshotManifest;

use crate::managed::{
    consumer::registry::{list_consumer_paths, load_consumer_definition},
    store::Store,
};

use super::doctor_runtime::check_command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorCheck {
    pub label: String,
    pub error: Option<String>,
}

impl DoctorCheck {
    pub fn passed(&self) -> bool {
        self.error.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn is_healthy(&self) -> bool {
        self.checks.iter().all(DoctorCheck::passed)
    }

    pub fn failures(&self) -> impl Iterator<Item = &DoctorCheck> {
        self.checks.iter().filter(|check| !check.passed())
    }

    pub(super) fn pass(&mut self, label: impl Into<String>) {
        self.checks.push(DoctorCheck {
            label: label.into(),
            error: None,
        });
    }

    pub(super) fn fail(&mut self, label: impl Into<String>, error: impl ToString) {
        self.checks.push(DoctorCheck {
            label: label.into(),
            error: Some(error.to_string().replace('\n', "; ")),
        });
    }
}

pub(super) fn verify_source_state(path: &Path, manifest: &SnapshotManifest) -> Result<(), String> {
    crate::managed::config::reject_symlink_path(path).map_err(|error| error.to_string())?;
    let digest = arcana_index::repository::source_digest(path)
        .ok_or_else(|| format!("source state index is corrupt: {}", path.display()))?;
    if !manifest.state_commit.is_empty() && digest != manifest.state_commit {
        return Err(format!(
            "source state digest {} does not match CURRENT snapshot state {}",
            digest, manifest.state_commit
        ));
    }
    Ok(())
}

pub(super) fn verify_snapshot(store: &Store) -> (SnapshotManifest, Option<String>) {
    let selected = match store.pin("CURRENT") {
        Ok(selected) => selected,
        Err(error) => return (empty_manifest(), Some(error.to_string())),
    };
    let (_, manifest) = match selected.current() {
        Ok(current) => current,
        Err(error) => return (empty_manifest(), Some(error.to_string())),
    };
    let error =
        arcana_index::reader::SnapshotMetadata::load(store.root(), &selected.pin.snapshot_id)
            .and_then(|input| input.verify_objects())
            .err()
            .map(|error| error.to_string());
    (manifest, error)
}

pub(super) fn manifest_languages(manifest: &SnapshotManifest) -> Vec<String> {
    let mut languages = std::collections::BTreeSet::new();
    for entry in manifest.languages.as_deref().unwrap_or_default() {
        match entry.language.as_str() {
            "interstack" => {}
            language if language.starts_with("generic-") => {
                languages.insert("generic".to_owned());
            }
            language => {
                languages.insert(language.to_owned());
            }
        }
    }
    languages.into_iter().collect()
}

pub(super) fn inspect_consumers(root: &Path, report: &mut DoctorReport) {
    let paths = match list_consumer_paths(root) {
        Ok(paths) => paths,
        Err(error) => {
            report.fail("registered consumer definitions", error.to_string());
            return;
        }
    };
    if paths.is_empty() {
        report.pass("registered consumer definitions");
        return;
    }
    for path in paths {
        inspect_consumer(&path, report);
    }
}

fn inspect_consumer(path: &Path, report: &mut DoctorReport) {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("<invalid>")
        .to_owned();
    match load_consumer_definition(path) {
        Ok(definition) => {
            report.pass(format!("consumer definition: {name}"));
            match check_command(&definition.command) {
                Ok(()) => report.pass(format!("consumer command: {name}")),
                Err(error) => report.fail(format!("consumer command: {name}"), error),
            }
        }
        Err(error) => {
            report.fail(format!("consumer definition: {name}"), error.to_string());
            report.fail(
                format!("consumer command: {name}"),
                "definition unavailable",
            );
        }
    }
}

fn empty_manifest() -> SnapshotManifest {
    SnapshotManifest {
        version: arcana_index::storage::SNAPSHOT_VERSION,
        state_commit: String::new(),
        languages: Some(Vec::new()),
    }
}
