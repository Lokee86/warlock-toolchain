use atomicwrites::replace_atomic;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::StorageError;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

const MAX_OBJECT_BYTES: u64 = 512 * 1024 * 1024;

/// Read only ordinary, confined files. Limit both initial allocation and the
/// bytes consumed in case a file grows after the metadata check.
pub(super) fn read_immutable(path: &Path) -> Result<Vec<u8>, StorageError> {
    crate::config::reject_symlink_path(path)?;
    read_regular(path, fs::metadata(path)?)
}

// Used only beneath the checked object directory. Both descendants are
// generated from a validated object ID; never accept arbitrary relative paths.
pub(super) fn read_sharded_object(path: &Path) -> Result<Vec<u8>, StorageError> {
    let shard = path
        .parent()
        .ok_or(StorageError::InvalidObject("object path"))?;
    let dir = fs::symlink_metadata(shard)?;
    if !dir.is_dir() || crate::config::is_redirected(&dir) {
        return Err(StorageError::InvalidObject("invalid object directory"));
    }
    let metadata = fs::symlink_metadata(path)?;
    if crate::config::is_redirected(&metadata) {
        return Err(StorageError::InvalidObject("redirected object"));
    }
    read_regular(path, metadata)
}

fn read_regular(path: &Path, metadata: fs::Metadata) -> Result<Vec<u8>, StorageError> {
    if !metadata.is_file() || metadata.len() > MAX_OBJECT_BYTES {
        return Err(StorageError::InvalidObject("object size"));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)?
        .take(MAX_OBJECT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_OBJECT_BYTES {
        return Err(StorageError::InvalidObject("object size"));
    }
    Ok(bytes)
}

pub(crate) fn write_immutable(path: &Path, data: &[u8]) -> Result<(), StorageError> {
    if data.len() as u64 > MAX_OBJECT_BYTES {
        return Err(StorageError::InvalidObject("object size"));
    }
    match read_immutable(path) {
        Ok(existing) if existing == data => Ok(()),
        Ok(_) => Err(StorageError::Collision(path.display().to_string())),
        Err(StorageError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            install_immutable(path, data)
        }
        Err(error) => Err(error),
    }
}

fn install_immutable(path: &Path, data: &[u8]) -> Result<(), StorageError> {
    let temporary = write_temporary(path, data)?;
    match fs::rename(&temporary, path) {
        Ok(()) => sync_parent(path),
        Err(error) => {
            let matched = read_immutable(path).is_ok_and(|existing| existing == data);
            let _ = fs::remove_file(&temporary);
            if matched { Ok(()) } else { Err(error.into()) }
        }
    }
}

pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<(), StorageError> {
    crate::config::reject_symlink_path(path)?;
    let temporary = write_temporary(path, data)?;
    if let Err(error) = replace_atomic(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    sync_parent(path)
}

fn write_temporary(destination: &Path, data: &[u8]) -> Result<PathBuf, StorageError> {
    let directory = destination.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory)?;

    for _ in 0..128 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(".lexicon-tmp-{}-{sequence}", std::process::id()));
        let file = OpenOptions::new().write(true).create_new(true).open(&path);
        match file {
            Ok(mut file) => {
                if let Err(error) = set_file_mode(&file) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error.into());
                }
                if let Err(error) = write_and_sync(&mut file, data) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error.into());
                }
                drop(file);
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate Arcana temporary file",
    )
    .into())
}

fn write_and_sync(file: &mut File, data: &[u8]) -> io::Result<()> {
    file.write_all(data)?;
    file.sync_all()
}

#[cfg(unix)]
fn set_file_mode(file: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn set_file_mode(_file: &File) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn sync_parent(path: &Path) -> Result<(), StorageError> {
    let directory = File::open(path.parent().unwrap_or_else(|| Path::new(".")))?;
    directory.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn sync_parent(_path: &Path) -> Result<(), StorageError> {
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn storage_refuses_redirected_shards_before_creating_directories() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("lexicon-shards-{}-{nonce}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let outside = base.join("other");
    fs::create_dir(&outside).unwrap();
    let link = base.join("objects");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let destination = link.join("ab/cd/object");
    assert!(write_atomic(&destination, b"new").is_err());
    assert!(write_immutable(&destination, b"new").is_err());
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    fs::remove_dir_all(base).unwrap();
}
