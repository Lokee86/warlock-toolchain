//! The writer serializes journal updates. CURRENT is the only commit point.
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use arcana_index::config::reject_symlink_path;
use serde::{Deserialize, Serialize};

use super::{digest, generation_dir, invalid, manifest, pointer, read_limited, sync_directory};

pub(super) const PREFIX: &str = ".txn-";
pub(super) const TOKEN_LEN: usize = 20;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    pub transaction: String,
    pub base: Option<String>,
    pub snapshot_id: String,
    pub candidate: Option<String>,
}

impl Journal {
    pub fn write(&self, root: &Path) -> io::Result<()> {
        replace(&root.join("PENDING"), &serde_json::to_vec(self)?)?;
        sync_directory(root)
    }

    fn stage(&self, root: &Path) -> io::Result<PathBuf> {
        let token = self
            .transaction
            .strip_prefix(PREFIX)
            .filter(|s| s.len() == TOKEN_LEN)
            .ok_or_else(|| invalid("invalid publication journal stage name"))?;
        if !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(invalid("invalid staging token"));
        }
        let path = root.join("generations").join(&self.transaction);
        reject_symlink_path(&path)?;
        Ok(path)
    }

    fn validate(&self) -> io::Result<()> {
        digest(&self.snapshot_id)?;
        for g in [self.base.as_deref(), self.candidate.as_deref()]
            .into_iter()
            .flatten()
        {
            digest(g)?;
        }
        if self.candidate.is_some() && self.candidate == self.base {
            return Err(invalid("journal reuses its previous generation"));
        }
        Ok(())
    }

    fn verify_stage(&self, path: &Path) -> io::Result<()> {
        if read_limited(&path.join("transaction"), 128)? != self.transaction.as_bytes() {
            return Err(invalid("refusing to discard an unowned Arcana stage"));
        }
        Ok(())
    }

    fn verify_candidate(&self, root: &Path, path: &Path, generation: &str) -> io::Result<()> {
        let record = manifest::Manifest::read_for_rebuild(path, generation)?;
        let history = root.join("history").join(digest(generation)?);
        reject_symlink_path(&history)?;
        if record.transaction != self.transaction
            || record.snapshot_id != self.snapshot_id
            || history.try_exists()?
        {
            return Err(invalid(
                "refusing to discard an unrelated Arcana generation",
            ));
        }
        Ok(())
    }

    pub(super) fn finish(&self, root: &Path, generation: &str) -> io::Result<()> {
        #[cfg(test)]
        super::recovery_tests::checkpoint("committed")?;
        // Only committed generations are eligible for explicit historical reads.
        sync_directory(root)?;
        let history = root.join("history");
        reject_symlink_path(&history)?;
        fs::create_dir_all(&history)?;
        replace(
            &history.join(digest(generation)?),
            self.snapshot_id.as_bytes(),
        )?;
        sync_directory(&history)?;
        #[cfg(test)]
        super::recovery_tests::checkpoint("history")?;
        retire(root)
    }
}

pub(super) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    reject_symlink_path(path)?;
    let dir = path
        .parent()
        .ok_or_else(|| invalid("missing parent for Arcana state file"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    // Do the directory sync separately. A failure after replacing CURRENT
    // must report a committed generation with bookkeeping outstanding.
    #[cfg(test)]
    if path.ends_with("CURRENT") {
        super::recovery_tests::checkpoint("head")?;
    }
    let temp = tmp.into_temp_path();
    #[cfg(unix)]
    {
        // atomicwrites also fsyncs the parent on Unix. A post-rename sync
        // error there would misclassify a successful commit as a rollback.
        fs::rename(&temp, path)
    }
    #[cfg(not(unix))]
    {
        atomicwrites::replace_atomic(&temp, path)
    }
}

fn retire(root: &Path) -> io::Result<()> {
    let path = root.join("PENDING");
    reject_symlink_path(&path)?;
    fs::remove_file(path)?;
    sync_directory(root)
}

pub(super) fn pending(root: &Path) -> io::Result<bool> {
    let path = root.join("PENDING");
    reject_symlink_path(&path)?;
    path.try_exists()
}

/// Must run under the repository writer lock. No timestamp or directory scan
/// participates in choosing a head. Abandoned candidates never become live.
pub(crate) fn recover(root: &Path) -> io::Result<Option<String>> {
    if !pending(root)? {
        return Ok(None);
    }
    let bytes = read_limited(&root.join("PENDING"), 4096)?;
    let pending: Journal = serde_json::from_slice(&bytes).map_err(|err| {
        invalid(format!(
            "invalid Arcana journal; inspect the interrupted publication: {err}"
        ))
    })?;
    pending.validate()?;
    let stage = pending.stage(root)?;
    let current = pointer(root)?;
    if let Some(g) = &pending.candidate
        && current.as_ref() == Some(g)
    {
        return recover_committed(root, &pending, &stage, g).map(Some);
    }
    validate_base(root, &current, &pending.base)?;
    discard_uncommitted(root, &pending, &stage)?;
    Ok(None)
}

fn validate_base(root: &Path, current: &Option<String>, base: &Option<String>) -> io::Result<()> {
    if current != base {
        return Err(invalid(
            "Arcana CURRENT matches neither side of the interrupted transaction",
        ));
    }
    if let Some(g) = current {
        // An interrupted explicit rebuild may be repairing a broken graph.
        // Authenticate the unchanged base, without requiring a healthy graph.
        let record = manifest::Manifest::read_for_rebuild(&generation_dir(root, g)?, g)?;
        super::index(root, &record.snapshot_id)?;
    }
    Ok(())
}

fn recover_committed(
    root: &Path,
    pending: &Journal,
    stage: &Path,
    generation: &str,
) -> io::Result<String> {
    let (head, input) = manifest::load(root, generation)?;
    let record = manifest::Manifest::read(&generation_dir(root, generation)?, generation)?;
    if head.snapshot_id != pending.snapshot_id
        || record.transaction != pending.transaction
        || stage.try_exists()?
    {
        return Err(invalid(
            "committed Arcana journal does not match its generation",
        ));
    }
    input.verify_objects().map_err(io::Error::other)?;
    pending.finish(root, generation)?;
    Ok(head.snapshot_id)
}

fn uncommitted_path(root: &Path, pending: &Journal, stage: &Path) -> io::Result<Option<PathBuf>> {
    let stage_exists = stage.try_exists()?;
    let mut abandoned = stage_exists.then(|| stage.to_owned());
    if let Some(g) = &pending.candidate {
        let candidate = generation_dir(root, g)?;
        if candidate.try_exists()? {
            if stage_exists {
                return Err(invalid("Arcana staging and installed candidate both exist"));
            }
            abandoned = Some(candidate);
        }
        if let Some(path) = &abandoned {
            pending.verify_candidate(root, path, g)?;
        }
    }
    if let Some(path) = &abandoned {
        pending.verify_stage(path)?;
    }
    Ok(abandoned)
}

fn discard_uncommitted(root: &Path, pending: &Journal, stage: &Path) -> io::Result<()> {
    let abandoned = uncommitted_path(root, pending, stage)?;
    if let Some(generation) = &pending.candidate {
        crate::managed::consumer::discard_uncommitted_intents(
            root,
            generation,
            &pending.snapshot_id,
            &pending.transaction,
        )?;
    }
    let Some(path) = abandoned else {
        return retire(root);
    };
    // Recovery recognizes both locations. Keep the marker and manifest
    // intact until no journal can refer to either one.
    if path != stage {
        fs::rename(path, stage)?;
    }
    sync_directory(&root.join("generations"))?;
    super::gc::clear_payload(stage)?;
    #[cfg(test)]
    super::recovery_tests::checkpoint("rollback")?;
    retire(root)?;
    // A crash here leaves only inert records outside the generation namespace.
    fs::remove_dir_all(stage)
}
