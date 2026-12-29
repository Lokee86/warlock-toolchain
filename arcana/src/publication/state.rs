//! Generation identities and confined filesystem access shared by readers and writers.
use std::fs::{self, File};
use std::io::{self, Read};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use arcana_graph::repository::RepositoryQuerySnapshot;
use arcana_index::StorageError;
use arcana_index::config::reject_symlink_path;
use arcana_index::reader::SnapshotMetadata;
use fs2::FileExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub generation: String,
    pub snapshot_id: String,
    pub graph: PathBuf,
    pub warnings: Vec<String>,
}

/// The shared lease covers index objects, graph and vectors. It conflicts
/// only with reclamation, so a slow request never blocks another scan.
#[derive(Debug)]
pub struct Pin {
    pub(super) head: Head,
    pub(super) root: PathBuf,
    pub(super) validated: Mutex<Option<RepositoryQuerySnapshot>>,
    pub(super) _lease: File,
}

impl Pin {
    /// Consume the query handle retained by a query-specific pin, if present.
    pub fn take_validated_query(&self) -> io::Result<Option<RepositoryQuerySnapshot>> {
        Ok(self
            .validated
            .lock()
            .map_err(|_| io::Error::other("Arcana pin lock poisoned"))?
            .take())
    }

    /// File paths and content IDs recorded by this pinned generation.
    pub fn source_digests(&self) -> io::Result<impl Iterator<Item = (String, String)>> {
        SnapshotMetadata::indexed_sources(&self.root, &self.snapshot_id).map_err(io::Error::other)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl Deref for Pin {
    type Target = Head;
    fn deref(&self) -> &Head {
        &self.head
    }
}

#[derive(Debug)]
pub(crate) struct Publication {
    pub pin: Pin,
    pub mode: String,
    pub fallback: Option<String>,
    pub cleanup_pending: bool,
}

pub(super) fn check_history(root: &Path, generation: &str) -> io::Result<String> {
    let bytes = read_limited(&root.join("history").join(digest(generation)?), 128)?;
    let id = String::from_utf8(bytes).map_err(|_| invalid("invalid history record"))?;
    digest(&id)?;
    Ok(id)
}

pub(super) fn reader_lease(root: &Path) -> io::Result<File> {
    let path = root.join("READERS");
    reject_symlink_path(&path)?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound && pointer(root)?.is_none() => {
            return Err(no_current());
        }
        Err(err) => return Err(damaged_if_missing(err)),
    };
    FileExt::lock_shared(&file)?;
    Ok(file)
}

pub(super) fn index(root: &Path, snapshot: &str) -> io::Result<SnapshotMetadata> {
    SnapshotMetadata::load(root, snapshot).map_err(|err| match err {
        StorageError::Io(e) => damaged_if_missing(e),
        _ => invalid(err.to_string()),
    })
}

pub(super) fn generation_dir(root: &Path, g: &str) -> io::Result<PathBuf> {
    let path = root.join("generations").join(digest(g)?);
    reject_symlink_path(&path)?;
    Ok(path)
}

pub(super) fn digest(id: &str) -> io::Result<&str> {
    arcana_index::validate_sha256_id(id).map_err(|_| invalid("invalid Arcana identity"))?;
    Ok(&id[7..])
}

pub(super) fn pointer(root: &Path) -> io::Result<Option<String>> {
    let bytes = match read_limited(&root.join("CURRENT"), 128) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let id = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or_else(|| invalid("malformed Arcana CURRENT"))?;
    digest(id)?;
    Ok(Some(id.to_owned()))
}

pub(super) fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    reject_symlink_path(path)?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(invalid("invalid Arcana record length"));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("Arcana record exceeds length limit"));
    }
    Ok(bytes)
}

pub(crate) fn sync_directory(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

pub(super) fn no_current() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "no published Arcana generation; run arcana init",
    )
}

pub(super) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(super) fn damaged_if_missing(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::NotFound {
        invalid("Arcana publication is incomplete; run arcana rebuild")
    } else {
        e
    }
}

pub(super) fn validate_tree(path: &Path) -> io::Result<()> {
    reject_symlink_path(path)?;
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            validate_tree(&entry?.path())?;
        }
    }
    Ok(())
}

pub(super) fn clear_payload(path: &Path) -> io::Result<()> {
    let children = payload_entries(path, &path.join("transaction"), &path.join("manifest.json"))?;
    remove_payload(path, children)
}

pub(super) fn payload_entries(
    path: &Path,
    marker: &Path,
    manifest: &Path,
) -> io::Result<Vec<fs::DirEntry>> {
    let mut children = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let child = entry.path();
        if child.as_path() != marker && child.as_path() != manifest {
            children.push(entry);
        }
    }
    Ok(children)
}

pub(super) fn remove_payload(path: &Path, children: Vec<fs::DirEntry>) -> io::Result<()> {
    validate_tree(path)?;
    // Preserve both ownership records while generation contents are removed.
    for entry in children {
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    sync_directory(path)
}
