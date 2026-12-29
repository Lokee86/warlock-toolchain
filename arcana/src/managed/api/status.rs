use std::path::{Path, PathBuf};

use arcana_index::{AdapterHost, IndexBuilder};

use crate::managed::{
    config::{clean_path, load_at, state_root, verify_repository},
    consumer::registry::list_consumer_paths,
};
use crate::publication::{pin, state::Pin};

use super::{error::ArcanaError, handle::Arcana};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReport {
    pub repository_root: PathBuf,
    pub current_snapshot_id: Option<String>,
    pub generation: Option<String>,
    pub warnings: Vec<String>,
    pub stale: bool,
    pub detected_languages: Vec<String>,
    pub enabled_languages: Vec<String>,
    pub registered_consumers: Vec<String>,
}

pub fn status(repository: impl AsRef<Path>) -> Result<StatusReport, ArcanaError> {
    let repository = absolute(repository.as_ref())?;
    status_at(&repository, &state_root(&repository))
}

pub fn status_at(repository: &Path, state: &Path) -> Result<StatusReport, ArcanaError> {
    status_with_host(repository, state, None)
}

fn status_with_host(
    repository: &Path,
    state: &Path,
    host: Option<&AdapterHost>,
) -> Result<StatusReport, ArcanaError> {
    let root = absolute(state)?;
    verify_repository(repository, &root)?;
    match pin(&root, None) {
        Ok(pin) => pinned_status(repository, &root, &pin, host),
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && !root.join("CURRENT").try_exists()? =>
        {
            let config = load_at(&root).map_err(ArcanaError::new)?;
            Ok(StatusReport {
                repository_root: absolute(repository)?,
                current_snapshot_id: None,
                generation: None,
                warnings: Vec::new(),
                stale: true,
                detected_languages: Vec::new(),
                enabled_languages: config.enabled_languages,
                registered_consumers: registered_consumer_names(&root)?,
            })
        }
        Err(error) => Err(error.into()),
    }
}

pub fn status_for_pin(
    repository: &Path,
    state: &Path,
    pin: &Pin,
) -> Result<StatusReport, ArcanaError> {
    pinned_status(repository, state, pin, None)
}

fn pinned_status(
    repository: &Path,
    state: &Path,
    pin: &Pin,
    host: Option<&AdapterHost>,
) -> Result<StatusReport, ArcanaError> {
    let repository = absolute(repository)?;
    let root = absolute(state)?;
    if pin.root() != root {
        return Err(ArcanaError::new(
            "generation belongs to a different state directory",
        ));
    }
    verify_repository(&repository, &root)?;
    let config = load_at(&root).map_err(ArcanaError::new)?;
    let store = arcana_index::Store::new(&root).selected(&pin.snapshot_id)?;
    let (_, manifest) = store.current()?;
    let mut detected_languages = manifest
        .languages
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.language)
        .filter(|name| name != arcana_index::interstack::LANGUAGE)
        .collect::<Vec<_>>();
    detected_languages.sort();
    detected_languages.dedup();
    let configured;
    let host = match host {
        Some(host) => host,
        None => {
            configured = AdapterHost::new(&config.adapter_root);
            &configured
        }
    };
    let stale = IndexBuilder {
        repository: &repository,
        host,
        store: &store,
        enabled_languages: &config.enabled_languages,
    }
    .stale()?;
    Ok(StatusReport {
        repository_root: repository,
        current_snapshot_id: Some(pin.snapshot_id.clone()),
        generation: Some(pin.generation.clone()),
        warnings: pin.warnings.clone(),
        stale,
        detected_languages,
        enabled_languages: config.enabled_languages,
        registered_consumers: registered_consumer_names(&root)?,
    })
}

impl Arcana {
    pub fn status(&self) -> Result<StatusReport, ArcanaError> {
        status_with_host(
            self.repository(),
            self.state_root(),
            Some(&self.engine.host),
        )
    }
}

fn registered_consumer_names(state_root: &Path) -> Result<Vec<String>, ArcanaError> {
    Ok(list_consumer_paths(state_root)?
        .into_iter()
        .filter_map(|path| {
            path.file_stem()
                .and_then(|value| value.to_str())
                .map(str::to_owned)
        })
        .collect())
}

fn absolute(path: &Path) -> Result<PathBuf, ArcanaError> {
    if path.is_absolute() {
        return Ok(clean_path(path));
    }
    std::env::current_dir()
        .map(|current| clean_path(&current.join(path)))
        .map_err(Into::into)
}
