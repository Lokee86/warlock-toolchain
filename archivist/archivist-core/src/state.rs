//! Checked, atomic persistence for Archivist state files.
use crate::{
    ArchivistError,
    pathutil::{create_state_dir_all, verify_no_symlink_components},
};
use atomicwrites::{AllowOverwrite, AtomicFile};
use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::io::{self, Write};
use std::path::Path;

pub fn load_json<T: DeserializeOwned>(
    root: &Path,
    name: &str,
) -> Result<Option<T>, ArchivistError> {
    let path = verify_no_symlink_components(root, Path::new(name))?;
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|err| ArchivistError::InvalidConfig(format!("{}: {err}", path.display())))
}

pub fn save_json(root: &Path, name: &str, value: &impl Serialize) -> Result<(), ArchivistError> {
    let path = verify_no_symlink_components(root, Path::new(name))?;
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|err| ArchivistError::InvalidConfig(err.to_string()))?;
    if let Some(parent) = path.parent() {
        create_state_dir_all(parent)?;
    }
    AtomicFile::new(path, AllowOverwrite)
        .write(|file| file.write_all(&bytes))
        .map_err(|err| io::Error::other(err.to_string()))?;
    Ok(())
}
