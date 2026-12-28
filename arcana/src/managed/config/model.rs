use atomicwrites::{AllowOverwrite, AtomicFile};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use super::state_fs::prepare_state_directory;
use crate::managed::languages::{language_enabled, supported_languages};

use super::path::writable_state_root;

pub use arcana_index::config::{ANALYSIS_CONFIG_ID, CONFIG_VERSION};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub version: u64,
    pub repository_root: PathBuf,
    pub adapter_root: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enabled_languages: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            repository_root: PathBuf::new(),
            adapter_root: String::new(),
            enabled_languages: Vec::new(),
        }
    }
}

impl Config {
    pub fn language_enabled(&self, language: &str) -> bool {
        language_enabled(language, &self.enabled_languages)
    }
}

pub fn normalize_enabled_languages(enabled_languages: &[String]) -> Result<Vec<String>, String> {
    let supported = supported_languages();
    let mut normalized = enabled_languages.to_vec();
    normalized.sort();
    normalized.dedup();
    if let Some(language) = normalized
        .iter()
        .find(|language| !supported.contains(language))
    {
        return Err(format!("unsupported Arcana language {language:?}"));
    }
    Ok(normalized)
}

pub fn save_config(repository: &Path, adapter_root: &Path) -> Result<Config, String> {
    let state = writable_state_root(repository)?;
    let _guard = crate::managed::Store::new(&state)
        .lock()
        .map_err(|error| error.to_string())?;
    save_at(repository, &state, adapter_root, None)
}

pub fn save_config_with_languages(
    repository: &Path,
    adapter_root: &Path,
    enabled_languages: &[String],
) -> Result<Config, String> {
    let state = writable_state_root(repository)?;
    let _guard = crate::managed::Store::new(&state)
        .lock()
        .map_err(|error| error.to_string())?;
    save_at(repository, &state, adapter_root, Some(enabled_languages))
}

pub fn update_enabled_languages(
    repository: &Path,
    enabled_languages: &[String],
) -> Result<Config, String> {
    update_enabled_languages_at(
        repository,
        &writable_state_root(repository)?,
        enabled_languages,
    )
}

pub fn update_enabled_languages_at(
    repository: &Path,
    state: &Path,
    enabled_languages: &[String],
) -> Result<Config, String> {
    super::validated_state_root(repository, state)?;
    let _guard = crate::managed::Store::new(state)
        .lock()
        .map_err(|error| error.to_string())?;
    verify_repository(repository, state).map_err(|error| error.to_string())?;
    let mut value = load_at(state)?;
    value.enabled_languages = normalize_enabled_languages(enabled_languages)?;
    write_config(state, &value)?;
    Ok(value)
}

pub fn load_config(repository: &Path) -> Result<Config, String> {
    let state = writable_state_root(repository)?;
    verify_repository(repository, &state).map_err(|error| error.to_string())?;
    load_at(&state)
}

pub fn load_at(state: &Path) -> Result<Config, String> {
    let path = state.join("config.json");
    super::reject_symlink_path(&path).map_err(|error| error.to_string())?;
    let data = fs::read(&path).map_err(|error| format!("read Arcana configuration: {error}"))?;
    let mut value: Config = serde_json::from_slice(&data)
        .map_err(|error| format!("decode Arcana configuration: {error}"))?;
    if value.version != CONFIG_VERSION {
        return Err(format!(
            "unsupported Arcana configuration version {}",
            value.version
        ));
    }
    value.enabled_languages = normalize_enabled_languages(&value.enabled_languages)
        .map_err(|error| format!("validate Arcana enabled languages: {error}"))?;
    Ok(value)
}

/// Never open a generation belonging to a different checkout, even with a state override.
pub fn verify_repository(repository: &Path, state: &Path) -> std::io::Result<()> {
    let state = super::validated_state_root(repository, state).map_err(std::io::Error::other)?;
    let config = load_at(&state).map_err(std::io::Error::other)?;
    if config.repository_root != fs::canonicalize(repository)? {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "Arcana state belongs to a different repository",
        ));
    }
    Ok(())
}

pub(crate) fn save_at(
    repository: &Path,
    state: &Path,
    adapter_root: &Path,
    languages: Option<&[String]>,
) -> Result<Config, String> {
    let enabled_languages = match languages {
        Some(languages) => normalize_enabled_languages(languages)?,
        None => load_at(state)
            .map(|config| config.enabled_languages)
            .unwrap_or_default(),
    };
    if state
        .join("config.json")
        .try_exists()
        .map_err(|error| error.to_string())?
    {
        verify_repository(repository, state).map_err(|error| error.to_string())?;
    }
    let value = Config {
        version: CONFIG_VERSION,
        repository_root: fs::canonicalize(repository).map_err(|error| error.to_string())?,
        adapter_root: absolute_path(adapter_root)?.to_string_lossy().into_owned(),
        enabled_languages,
    };
    write_config(state, &value)?;
    Ok(value)
}

fn write_config(state: &Path, value: &Config) -> Result<(), String> {
    prepare_state_directory(state).map_err(|error| error.to_string())?;
    let mut data = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("encode Arcana configuration: {error}"))?;
    data.push(b'\n');
    let path = state.join("config.json");
    let permissions = match fs::symlink_metadata(&path) {
        Ok(info) if !info.is_file() || info.permissions().readonly() => {
            return Err(format!(
                "refusing to replace linked, read-only or non-file configuration: {}",
                path.display()
            ));
        }
        Ok(info) => Some(info.permissions()),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(format!("inspect Arcana configuration: {error}")),
    };
    // An interrupted reinitialization must not truncate the previous selection.
    AtomicFile::new(path, AllowOverwrite)
        .write(|file| {
            if let Some(permissions) = permissions {
                file.set_permissions(permissions)?;
            }
            file.write_all(&data)
        })
        .map_err(|error| format!("write Arcana configuration: {error}"))
}

fn absolute_path(path: &Path) -> Result<std::path::PathBuf, String> {
    if path.is_absolute() {
        return Ok(super::path::clean_path(path));
    }
    std::env::current_dir()
        .map(|current| super::path::clean_path(&current.join(path)))
        .map_err(|error| format!("resolve adapter root: {error}"))
}
