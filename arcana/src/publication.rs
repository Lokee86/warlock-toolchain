//! Atomic publication of one immutable index and graph. Only the managed
//! writer installs generations. Readers never inspect pending work or repair it.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use arcana_index::StorageError;
use arcana_index::config::reject_symlink_path;
use arcana_index::reader::SnapshotMetadata;
use fs2::FileExt;

mod gc;
mod journal;
mod manifest;
mod writer;

pub(crate) use gc::{generation_snapshot, graph_deletions, prune_graphs};
pub(crate) use journal::recover;
pub(crate) use writer::publish;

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
    head: Head,
    root: PathBuf,
    validated: Mutex<Option<crate::repository::RepositoryQuerySnapshot>>,
    _lease: File,
}

impl Pin {
    /// Keep this pin alive for the session. The export uses recorded adapter
    /// choices, even when a path alone would select another language.
    pub fn protocol(
        &self,
    ) -> Result<crate::protocol::ProtocolSnapshot, crate::protocol::ProtocolError> {
        let query = self.take_validated_query()?;
        let snapshot = match query {
            Some(query) => crate::protocol::ProtocolSnapshot::from_validated(query),
            None => crate::protocol::ProtocolSnapshot::open(&self.graph)?,
        };
        Ok(snapshot.with_source_languages(self.source_languages()?))
    }

    /// Consume the query handle retained by a query-specific pin, if present.
    pub fn take_validated_query(
        &self,
    ) -> io::Result<Option<crate::repository::RepositoryQuerySnapshot>> {
        Ok(self
            .validated
            .lock()
            .map_err(|_| io::Error::other("Arcana pin lock poisoned"))?
            .take())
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

/// Read metadata while holding a writer or reclamation lock. Call pin for
/// every read that must retain access to the underlying files.
pub(crate) fn current(root: &Path) -> io::Result<Option<Head>> {
    pointer(root)?
        .map(|g| {
            manifest::load(root, &g)
                .map(|pair| pair.0)
                .map_err(damaged_if_missing)
        })
        .transpose()
}

/// A forced rebuild can repair a damaged graph, but never trusts a corrupt
/// pointer or an unauthenticated index as its source of facts.
pub(crate) fn current_index_id_for_rebuild(root: &Path) -> io::Result<Option<String>> {
    let Some(generation) = pointer(root)? else {
        return Ok(None);
    };
    let path = generation_dir(root, &generation)?;
    let record = manifest::Manifest::read_for_rebuild(&path, &generation)?;
    index(root, &record.snapshot_id)?;
    Ok(Some(record.snapshot_id))
}

/// Pin the selected physical generation. An explicit generation has to have
/// been committed in this store. Never silently replace it with a newer one.
pub fn pin(root: &Path, generation: Option<&str>) -> io::Result<Pin> {
    pin_inner(root, generation, false)
}

/// Pin a pair and retain its validated graph for one graph query session.
pub fn pin_for_query(root: &Path, generation: Option<&str>) -> io::Result<Pin> {
    pin_inner(root, generation, true)
}

fn pin_inner(root: &Path, generation: Option<&str>, retain_query: bool) -> io::Result<Pin> {
    let lease = reader_lease(root)?;
    let current = pointer(root)?;
    let g = generation.or(current.as_deref()).ok_or_else(no_current)?;
    let historical = (current.as_deref() != Some(g))
        .then(|| check_history(root, g))
        .transpose()?;
    let (head, _, query) = manifest::load_pinned(root, g).map_err(damaged_if_missing)?;
    if historical.is_some_and(|s| s != head.snapshot_id) {
        return Err(invalid(
            "history record does not match the selected generation",
        ));
    }
    Ok(Pin {
        head,
        root: root.to_owned(),
        validated: Mutex::new(retain_query.then_some(query)),
        _lease: lease,
    })
}

/// Select a managed pair belonging to an explicitly authorized checkout.
pub fn pin_repository(repo: &Path, state: &Path, generation: Option<&str>) -> io::Result<Pin> {
    crate::managed::config::verify_repository(repo, state)?;
    pin(state, generation)
}

pub fn pin_repository_for_query(
    repo: &Path,
    state: &Path,
    generation: Option<&str>,
) -> io::Result<Pin> {
    crate::managed::config::verify_repository(repo, state)?;
    pin_for_query(state, generation)
}

/// Explicit standalone artifacts have no managed lifetime. A path under the
/// managed generation layout must name a committed, still-retained pair.
pub fn pin_graph_path(graph: &Path) -> io::Result<Option<Pin>> {
    pin_graph_path_inner(graph, false)
}

pub fn pin_graph_path_for_query(graph: &Path) -> io::Result<Option<Pin>> {
    pin_graph_path_inner(graph, true)
}

fn pin_graph_path_inner(graph: &Path, retain_query: bool) -> io::Result<Option<Pin>> {
    reject_symlink_path(graph)?;
    let path = fs::canonicalize(graph)?;
    let mut ancestors = path.ancestors();
    let (Some(graph_dir), Some(generation), Some(generations), Some(root)) = (
        ancestors.next(),
        ancestors.next(),
        ancestors.next(),
        ancestors.next(),
    ) else {
        return Ok(None);
    };
    if !graph_dir.ends_with("graph")
        || !generations.ends_with("generations")
        || !root.ends_with("v2")
    {
        return Ok(None);
    }
    let name = generation
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or_else(|| invalid("invalid generation path"))?;
    let pin = pin_inner(root, Some(&format!("sha256:{name}")), retain_query)?;
    if fs::canonicalize(&pin.graph)? != path {
        return Err(invalid("explicit graph does not match its generation"));
    }
    Ok(Some(pin))
}

/// Resolve a semantic ID to the current pair first, then committed history.
pub fn pin_snapshot(root: &Path, snapshot_id: &str) -> io::Result<Pin> {
    digest(snapshot_id)?;
    let lease = reader_lease(root)?;
    let current = pointer(root)?.ok_or_else(no_current)?;
    // A damaged current graph cannot invalidate a different, retained snapshot.
    let directory = generation_dir(root, &current)?;
    let current_record =
        manifest::Manifest::read_for_rebuild(&directory, &current).map_err(damaged_if_missing)?;
    let head = if current_record.snapshot_id == snapshot_id {
        manifest::load(root, &current)
            .map_err(damaged_if_missing)?
            .0
    } else {
        let history = root.join("history");
        reject_symlink_path(&history)?;
        let mut names = fs::read_dir(history)?
            .map(|e| e.map(|v| v.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        // An explicit physical generation is required for graph-local IDs.
        // Equivalent semantic selections break ties deterministically.
        names.sort_unstable();
        history_match(root, &names, snapshot_id)?
    };
    Ok(Pin {
        head,
        root: root.to_owned(),
        validated: Mutex::new(None),
        _lease: lease,
    })
}

fn history_match(root: &Path, names: &[std::ffi::OsString], snapshot_id: &str) -> io::Result<Head> {
    for name in names {
        let g = format!("sha256:{}", name.to_string_lossy());
        if digest(&g).is_ok() && check_history(root, &g)? == snapshot_id {
            let (head, _) = manifest::load(root, &g).map_err(damaged_if_missing)?;
            if head.snapshot_id != snapshot_id {
                return Err(invalid("history does not match generation"));
            }
            return Ok(head);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "snapshot is unknown or expired",
    ))
}

fn check_history(root: &Path, generation: &str) -> io::Result<String> {
    let bytes = read_limited(&root.join("history").join(digest(generation)?), 128)?;
    let id = String::from_utf8(bytes).map_err(|_| invalid("invalid history record"))?;
    digest(&id)?;
    Ok(id)
}

fn reader_lease(root: &Path) -> io::Result<File> {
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

/// Called under the writer lock before revalidating a GC plan or deleting
/// any files. Do not wait for a reader that might itself be a consumer.
pub(crate) fn reclamation_guard(root: &Path) -> io::Result<File> {
    if journal::pending(root)? {
        return Err(invalid(
            "recover interrupted publication before reclamation",
        ));
    }
    let path = root.join("READERS");
    reject_symlink_path(&path)?;
    let guard = OpenOptions::new().read(true).write(true).open(path)?;
    FileExt::try_lock_exclusive(&guard).map_err(|err| {
        if err.kind() == io::ErrorKind::WouldBlock
            || err.raw_os_error() == fs2::lock_contended_error().raw_os_error()
        {
            io::Error::new(io::ErrorKind::WouldBlock, "Arcana generations are in use")
        } else {
            err
        }
    })?;
    Ok(guard)
}

fn index(root: &Path, snapshot: &str) -> io::Result<SnapshotMetadata> {
    SnapshotMetadata::load(root, snapshot).map_err(|err| match err {
        StorageError::Io(e) => damaged_if_missing(e),
        _ => invalid(err.to_string()),
    })
}

fn generation_dir(root: &Path, g: &str) -> io::Result<PathBuf> {
    let path = root.join("generations").join(digest(g)?);
    reject_symlink_path(&path)?;
    Ok(path)
}

fn digest(id: &str) -> io::Result<&str> {
    arcana_index::validate_sha256_id(id).map_err(|_| invalid("invalid Arcana identity"))?;
    Ok(&id[7..])
}

fn pointer(root: &Path) -> io::Result<Option<String>> {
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

fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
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

fn no_current() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "no published Arcana generation; run arcana init",
    )
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn damaged_if_missing(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::NotFound {
        invalid("Arcana publication is incomplete; run arcana rebuild")
    } else {
        e
    }
}

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod overlay_tests;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod tests;
