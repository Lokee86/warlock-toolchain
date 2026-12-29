use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use arcana_index::config::reject_symlink_path;
use arcana_index::reader::SnapshotMetadata;

use super::journal::{Journal, PREFIX, TOKEN_LEN, pending, recover, replace};
use super::manifest::{Manifest, load};
use super::state::{
    Head, Pin, Publication, generation_dir, index, invalid, pointer, reader_lease, sync_directory,
};
use crate::managed::consumer::intents::prepare_intents;
use crate::projection::build;

fn strict(warnings: &[String], fail_on_warnings: bool) -> io::Result<()> {
    if fail_on_warnings && !warnings.is_empty() {
        return Err(invalid(format!(
            "Arcana detected {} warning(s) with --fail-on-warnings: {}",
            warnings.len(),
            warnings[0]
        )));
    }
    Ok(())
}

/// Called by the managed coordinator under the same lock as fact preparation.
/// The callback checks source/configuration freshness and cancellation just
/// before committing or accepting an unchanged pair.
pub(crate) fn publish(
    root: &Path,
    snapshot_id: &str,
    force: bool,
    fail_on_warnings: bool,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<Publication> {
    if pending(root)? {
        return Err(invalid(
            "recover interrupted publication before starting another",
        ));
    }
    let input = index(root, snapshot_id)?;
    let prior = pointer(root)?;
    let base = match prior.as_deref() {
        Some(g) if !force => Some(load(root, g)?),
        _ => None,
    };
    if let Some((head, _)) = &base
        && head.snapshot_id == snapshot_id
    {
        return reuse_existing(root, &input, head, prior, fail_on_warnings, before_commit);
    }

    let lease = prepare_lease(root)?;
    let result = stage_and_install(
        root,
        &input,
        base.as_ref(),
        prior,
        fail_on_warnings,
        lease,
        before_commit,
    );
    recover_on_failure(root, result)
}

fn prepare_lease(root: &Path) -> io::Result<File> {
    let generations = root.join("generations");
    reject_symlink_path(&generations)?;
    fs::create_dir_all(&generations)?;
    let readers = root.join("READERS");
    reject_symlink_path(&readers)?;
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(readers)?
        .sync_all()?;
    reader_lease(root)
}

fn recover_on_failure(root: &Path, result: io::Result<Publication>) -> io::Result<Publication> {
    if let Err(err) = &result
        && let Err(cleanup) = recover(root)
    {
        return Err(io::Error::other(format!(
            "{err}; Arcana recovery needed: {cleanup}"
        )));
    }
    result
}

fn reuse_existing(
    root: &Path,
    input: &SnapshotMetadata,
    head: &Head,
    prior: Option<String>,
    fail_on_warnings: bool,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<Publication> {
    input.verify_objects().map_err(io::Error::other)?;
    strict(&head.warnings, fail_on_warnings)?;
    let lease = reader_lease(root)?;
    before_commit()?;
    if pointer(root)? != prior {
        return Err(invalid("Arcana head changed before reuse"));
    }
    Ok(Publication {
        pin: Pin {
            head: head.clone(),
            root: root.to_owned(),
            validated: std::sync::Mutex::new(None),
            _lease: lease,
        },
        mode: "existing".into(),
        fallback: None,
        cleanup_pending: false,
    })
}

fn stage_and_install(
    root: &Path,
    input: &SnapshotMetadata,
    base: Option<&(Head, SnapshotMetadata)>,
    prior: Option<String>,
    fail_on_warnings: bool,
    lease: File,
    before_commit: impl FnOnce() -> io::Result<()>,
) -> io::Result<Publication> {
    let generations = root.join("generations");
    let (stage, mut journal) = prepare_stage(root, input, prior, &generations)?;
    let graph = stage.path().join("graph");
    fs::create_dir(&graph)?;
    let projection = build(input, &graph, base.map(|(head, previous)| (head, previous)))?;
    strict(&projection.warnings, fail_on_warnings)?;
    #[cfg(test)]
    super::recovery_tests::checkpoint("manifest")?;
    let generation = Manifest::create(
        stage.path(),
        journal.transaction.clone(),
        input,
        projection.warnings.clone(),
        &projection.languages,
        &projection.locations,
    )?;
    let target = install_stage(root, &generations, stage, &mut journal, &generation)?;
    let head = Head {
        generation: generation.clone(),
        snapshot_id: journal.snapshot_id.clone(),
        graph: target.join("graph"),
        warnings: projection.warnings,
    };
    let pin = Pin {
        head,
        root: root.to_owned(),
        validated: std::sync::Mutex::new(None),
        _lease: lease,
    };
    // Intents are durable before CURRENT and bound to this transaction and G.
    // The registry lock prevents registration changes until the commit point.
    let _registry = prepare_intents(root, &pin, &journal.transaction).map_err(io::Error::other)?;
    #[cfg(test)]
    super::recovery_tests::checkpoint("intents")?;
    before_commit()?;
    if pointer(root)? != journal.base {
        return Err(invalid("Arcana head changed before commit"));
    }
    replace(&root.join("CURRENT"), format!("{generation}\n").as_bytes())?;
    // No errors after CURRENT changes may masquerade as a failed transaction.
    let cleanup_pending = journal.finish(root, &generation).is_err();
    Ok(Publication {
        pin,
        mode: projection.mode.to_owned(),
        fallback: projection.fallback.map(str::to_owned),
        cleanup_pending,
    })
}

fn prepare_stage(
    root: &Path,
    input: &SnapshotMetadata,
    prior: Option<String>,
    generations: &Path,
) -> io::Result<(tempfile::TempDir, Journal)> {
    let mut stage = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(TOKEN_LEN)
        .tempdir_in(generations)?;
    let token = stage
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("invalid Arcana staging name"))?
        .to_owned();
    let marker = stage.path().join("transaction");
    fs::write(&marker, token.as_bytes())?;
    #[cfg(test)]
    super::recovery_tests::checkpoint("stage-flush")?;
    File::options().write(true).open(marker)?.sync_all()?;
    sync_directory(stage.path())?;
    sync_directory(generations)?;
    let journal = Journal {
        transaction: token,
        base: prior,
        snapshot_id: input.id().to_owned(),
        candidate: None,
    };
    journal.write(root)?;
    // PENDING now owns cleanup, including errors before installation.
    stage.disable_cleanup(true);
    #[cfg(test)]
    super::recovery_tests::checkpoint("stage")?;
    Ok((stage, journal))
}

fn install_stage(
    root: &Path,
    generations: &Path,
    stage: tempfile::TempDir,
    journal: &mut Journal,
    generation: &str,
) -> io::Result<std::path::PathBuf> {
    let target = generation_dir(root, generation)?;
    if target.try_exists()? {
        return Err(invalid("Arcana generation identity collision"));
    }
    journal.candidate = Some(generation.to_owned());
    journal.write(root)?;
    let staged = stage.keep();
    #[cfg(test)]
    super::recovery_tests::checkpoint("install")?;
    fs::rename(staged, &target)?;
    #[cfg(test)]
    super::recovery_tests::checkpoint("installed")?;
    sync_directory(generations)?;
    Ok(target)
}
