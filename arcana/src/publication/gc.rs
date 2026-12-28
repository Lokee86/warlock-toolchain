//! Physical generations may share a semantic snapshot. Preserve the same
//! deterministic representative as pin_snapshot, plus current and consumer pins.
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use arcana_index::config::reject_symlink_path;

use super::{
    check_history, digest, generation_dir, invalid, journal, manifest::Manifest, no_current,
    pointer, read_limited, sync_directory,
};

const RETIRED_PREFIX: &str = ".retired-";

/// Called by the coordinator while holding a read or writer lock. Reclamation
/// already has an exclusive lease and must not try to acquire a nested reader.
pub(crate) fn generation_snapshot(root: &Path, generation: &str) -> io::Result<String> {
    let directory = generation_dir(root, generation)?;
    let record = Manifest::read(&directory, generation)?;
    if pointer(root)?.as_deref() != Some(generation)
        && check_history(root, generation)? != record.snapshot_id
    {
        return Err(invalid("protected history does not match its publication"));
    }
    super::index(root, &record.snapshot_id)?;
    Ok(record.snapshot_id)
}

pub(crate) fn graph_deletions(
    root: &Path,
    retained_snapshots: &BTreeSet<String>,
    protected_generations: &BTreeSet<String>,
) -> io::Result<Vec<String>> {
    if journal::pending(root)? {
        return Err(invalid(
            "recover interrupted publication before reclamation",
        ));
    }
    let current = pointer(root)?.ok_or_else(no_current)?;
    let mut represented = BTreeSet::from([generation_snapshot(root, &current)?]);
    validate_protected(root, retained_snapshots, protected_generations)?;
    let generations = collectible_generations(root, &current)?;
    let mut deletions = Vec::new();
    for generation in generations {
        if should_delete(
            root,
            &generation,
            retained_snapshots,
            protected_generations,
            &mut represented,
        )? {
            validate_deletion(root, &generation)?;
            deletions.push(generation);
        }
    }
    Ok(deletions)
}

fn validate_protected(
    root: &Path,
    retained_snapshots: &BTreeSet<String>,
    protected_generations: &BTreeSet<String>,
) -> io::Result<()> {
    for g in protected_generations {
        let snapshot = generation_snapshot(root, g)?;
        if !retained_snapshots.contains(&snapshot) {
            return Err(invalid("protected generation would lose its fact snapshot"));
        }
    }
    Ok(())
}

fn collectible_generations(root: &Path, current: &str) -> io::Result<Vec<String>> {
    let base = root.join("generations");
    reject_symlink_path(&base)?;
    let mut generations = Vec::new();
    for entry in fs::read_dir(&base)? {
        let g = format!("sha256:{}", entry?.file_name().to_string_lossy());
        if g != current && digest(&g).is_ok() {
            generations.push(g);
        }
    }
    generations.sort_unstable();
    Ok(generations)
}

fn should_delete(
    root: &Path,
    generation: &str,
    retained_snapshots: &BTreeSet<String>,
    protected_generations: &BTreeSet<String>,
    represented: &mut BTreeSet<String>,
) -> io::Result<bool> {
    let (record, committed) = generation_record(root, generation)?;
    if committed
        && record.builder == super::manifest::BUILDER
        && retained_snapshots.contains(&record.snapshot_id)
        && represented.insert(record.snapshot_id)
    {
        return Ok(false);
    }
    Ok(!protected_generations.contains(generation))
}

fn generation_record(root: &Path, generation: &str) -> io::Result<(Manifest, bool)> {
    let directory = generation_dir(root, generation)?;
    let record = Manifest::read_for_rebuild(&directory, generation)?;
    let marker = read_limited(&directory.join("transaction"), 128)?;
    if marker != record.transaction.as_bytes() {
        return Err(invalid("unowned Arcana generation"));
    }
    let history = root.join("history").join(digest(generation)?);
    reject_symlink_path(&history)?;
    let committed = history.try_exists()?;
    if committed && check_history(root, generation)? != record.snapshot_id {
        return Err(invalid("history does not match generation"));
    }
    Ok((record, committed))
}

fn validate_tree(path: &Path) -> io::Result<()> {
    reject_symlink_path(path)?;
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            validate_tree(&entry?.path())?;
        }
    }
    Ok(())
}

fn validate_deletion(root: &Path, generation: &str) -> io::Result<()> {
    let name = digest(generation)?;
    reject_symlink_path(&root.join("history").join(name))?;
    validate_tree(&root.join("vectors").join(name))?;
    validate_tree(&generation_dir(root, generation)?)?;
    let retired = retired_path(root, generation)?;
    reject_symlink_path(&retired)?;
    if retired.try_exists()? {
        return Err(invalid("Arcana retirement path already exists"));
    }
    Ok(())
}

fn retired_path(root: &Path, generation: &str) -> io::Result<PathBuf> {
    Ok(root
        .join("generations")
        .join(format!("{RETIRED_PREFIX}{}", digest(generation)?)))
}

fn resume_retirements(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root.join("generations"))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(hex) = name.to_str().and_then(|s| s.strip_prefix(RETIRED_PREFIX)) else {
            continue;
        };
        resume_retirement(root, &entry, hex)?;
    }
    Ok(())
}

fn resume_retirement(root: &Path, entry: &fs::DirEntry, hex: &str) -> io::Result<()> {
    let generation = format!("sha256:{hex}");
    if digest(&generation).is_ok() && entry.file_type()?.is_dir() {
        let path = entry.path();
        // A name in this namespace alone never authorizes disposal.
        if let Ok(record) = Manifest::read_for_rebuild(&path, &generation) {
            let history = root.join("history").join(hex);
            reject_symlink_path(&history)?;
            if !history.try_exists()? && !generation_dir(root, &generation)?.try_exists()? {
                dispose_retired(&path, &record)?;
            }
        }
    }
    Ok(())
}

fn dispose_retired(path: &Path, record: &Manifest) -> io::Result<()> {
    let marker = path.join("transaction");
    let manifest = path.join("manifest.json");
    let children = payload_entries(path, &marker, &manifest)?;
    reject_symlink_path(&marker)?;
    if marker.try_exists()? {
        if read_limited(&marker, 128)? != record.transaction.as_bytes() {
            return Ok(());
        }
        remove_payload(path, children)?;
        fs::remove_file(marker)?;
    } else if !children.is_empty() {
        // A marker can only be missing after all payload entries were removed.
        return Ok(());
    }
    // An interruption between these calls leaves only an empty, inert directory.
    fs::remove_file(manifest)?;
    fs::remove_dir(path)
}

pub(super) fn clear_payload(path: &Path) -> io::Result<()> {
    let children = payload_entries(path, &path.join("transaction"), &path.join("manifest.json"))?;
    remove_payload(path, children)
}

fn payload_entries(path: &Path, marker: &Path, manifest: &Path) -> io::Result<Vec<fs::DirEntry>> {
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

fn remove_payload(path: &Path, children: Vec<fs::DirEntry>) -> io::Result<()> {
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

pub(crate) fn prune_graphs(
    root: &Path,
    retained_snapshots: &BTreeSet<String>,
    protected_generations: &BTreeSet<String>,
    preview: &[String],
    _guard: &File,
) -> io::Result<usize> {
    let candidates = graph_deletions(root, retained_snapshots, protected_generations)?;
    if candidates != preview {
        return Err(invalid("retained generations changed since GC preview"));
    }
    let generations = root.join("generations");
    resume_retirements(root)?;
    for generation in &candidates {
        retire_generation(root, generation, &generations)?;
    }
    sync_directory(&generations)?;
    Ok(candidates.len())
}

fn retire_generation(root: &Path, generation: &str, generations: &Path) -> io::Result<()> {
    let directory = generation_dir(root, generation)?;
    let record = Manifest::read_for_rebuild(&directory, generation)?;
    let name = digest(generation)?;
    remove_generation_history(root, name)?;
    remove_generation_vectors(root, name)?;
    let retired = retired_path(root, generation)?;
    #[cfg(unix)]
    fs::rename(directory, &retired)?;
    #[cfg(not(unix))]
    atomicwrites::move_atomic(&directory, &retired)?;
    sync_directory(generations)?;
    dispose_retired(&retired, &record)?;
    Ok(())
}

fn remove_generation_history(root: &Path, name: &str) -> io::Result<()> {
    let history_dir = root.join("history");
    let history = history_dir.join(name);
    reject_symlink_path(&history)?;
    if history.try_exists()? {
        fs::remove_file(history)?;
        sync_directory(&history_dir)?;
    }
    Ok(())
}

fn remove_generation_vectors(root: &Path, name: &str) -> io::Result<()> {
    let vectors = root.join("vectors").join(name);
    reject_symlink_path(&vectors)?;
    if vectors.try_exists()? {
        fs::remove_dir_all(vectors)?;
    }
    Ok(())
}
