use std::path::{Path, PathBuf};

use crate::managed::{Store, state_root};

use super::ArcanaError;
use super::doctor_checks::{inspect_consumers, manifest_languages, verify_snapshot};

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

pub fn doctor(repository: impl AsRef<Path>) -> Result<DoctorReport, ArcanaError> {
    let repository = absolute(repository.as_ref())?;
    doctor_at(&repository, &state_root(&repository))
}

pub fn doctor_at(repository: &Path, state: &Path) -> Result<DoctorReport, ArcanaError> {
    let repository = absolute(repository)?;
    let state_dir = absolute(state)?;
    let mut report = DoctorReport::default();
    let config = match crate::managed::config::verify_repository(&repository, &state_dir)
        .map_err(|error| error.to_string())
        .and_then(|()| crate::managed::config::load_at(&state_dir))
    {
        Ok(config) => {
            report.pass("configuration loading");
            Some(config)
        }
        Err(error) => {
            report.fail("configuration loading", error);
            None
        }
    };

    let source_state_path = state_dir.join(arcana_index::repository::SOURCE_STATE_FILE);
    let store = Store::new(&state_dir);
    let (manifest, snapshot_error) = verify_snapshot(&store);

    if source_state_path.is_file() {
        match crate::managed::api::doctor_checks::verify_source_state(&source_state_path, &manifest)
        {
            Ok(()) => report.pass("source state index"),
            Err(error) => report.fail("source state index", error),
        }
    } else {
        report.fail(
            "source state index",
            format!(
                "source state index is missing: {}",
                source_state_path.display()
            ),
        );
    }

    match &snapshot_error {
        None => report.pass("CURRENT snapshot and referenced objects"),
        Some(error) => report.fail("CURRENT snapshot and referenced objects", error),
    }

    let adapter_root = config
        .as_ref()
        .map(|config| PathBuf::from(&config.adapter_root));
    let languages = manifest_languages(&manifest);
    let adapter_available = !languages.iter().any(|lang| external_adapter(lang))
        || adapter_root.as_ref().is_some_and(|root| root.is_dir());
    match (&config, &adapter_root, adapter_available) {
        (Some(_), Some(_), true) => report.pass("configured adapter root"),
        (Some(_), Some(root), false) => report.fail(
            "configured adapter root",
            format!("adapter root is not a directory: {}", root.display()),
        ),
        (None, _, _) => report.fail("configured adapter root", "configuration unavailable"),
        _ => report.fail("configured adapter root", "adapter root unavailable"),
    }

    if snapshot_error.is_some() && languages.is_empty() {
        report.fail(
            "detected language adapter directories",
            "snapshot unavailable",
        );
    } else if languages.is_empty() {
        report.pass("detected language adapter directories");
    } else {
        inspect_languages(
            &mut report,
            adapter_root.as_deref(),
            adapter_available,
            languages,
        );
    }

    inspect_consumers(&state_dir, &mut report);
    Ok(report)
}

fn external_adapter(language: &str) -> bool {
    matches!(language, "go" | "csharp" | "typescript")
}

fn inspect_languages(
    report: &mut DoctorReport,
    adapter_root: Option<&Path>,
    adapter_available: bool,
    languages: Vec<String>,
) {
    for language in languages {
        if !external_adapter(&language) {
            report.pass(format!("built-in adapter: {language}"));
        } else if !adapter_available {
            report.fail(
                format!("adapter directory: {language}"),
                "configured adapter root is unavailable",
            );
        } else if let Some(root) = adapter_root {
            if language == "go" {
                match crate::managed::adapters::go::verify_runtime_helper(root) {
                    Ok(()) => report.pass("runtime helper: go"),
                    Err(error) => report.fail("runtime helper: go", error),
                }
                continue;
            }
            if language == "csharp" {
                match crate::managed::adapters::csharp::verify_runtime_helper(root) {
                    Ok(()) => report.pass("runtime helper: csharp"),
                    Err(error) => report.fail("runtime helper: csharp", error),
                }
                continue;
            }
            if language == "typescript" {
                match crate::managed::adapters::typescript::verify_runtime_helper(root) {
                    Ok(()) => report.pass("runtime helper: typescript"),
                    Err(error) => report.fail("runtime helper: typescript", error),
                }
                continue;
            }
        }
    }
}

fn absolute(path: &Path) -> Result<PathBuf, ArcanaError> {
    if path.is_absolute() {
        return Ok(crate::managed::config::clean_path(path));
    }
    std::env::current_dir()
        .map(|current| crate::managed::config::clean_path(&current.join(path)))
        .map_err(Into::into)
}
