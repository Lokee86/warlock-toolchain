use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::config::Config;
use crate::diagnostics::ArchivistError;
use crate::ignore::IgnoreMatcher;
use crate::model::{DocsTree, FolderInfo};
use crate::pathutil::normalize_rel_path;

/// Deterministically scans `config.docs_root` under `repo_root`, respecting
/// `.docignore`, `files.exclude_patterns`, and `files.include_patterns`, while
/// skipping symlinks.
pub fn scan_docs_tree(
    repo_root: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
) -> Result<DocsTree, ArchivistError> {
    let root = crate::pathutil::clean_path(&std::path::absolute(repo_root)?);
    let repo_root = root.as_path();
    let docs_root =
        crate::pathutil::verify_no_symlink_components(repo_root, Path::new(&config.docs_root))
            .map_err(|err| ArchivistError::UnsafePath(err.to_string()))?;
    if Path::new(&config.index_file).file_name() != Some(config.index_file.as_ref()) {
        return Err(ArchivistError::InvalidConfig(
            "index_file must be a file name".into(),
        ));
    }
    let includes = build_globset(&config.files.include_patterns)?;
    let mut folders = BTreeMap::new();
    if docs_root.is_dir() {
        walk_folder(
            repo_root,
            &docs_root,
            config,
            ignore,
            &includes,
            &mut folders,
        )?;
    }
    Ok(DocsTree {
        root: docs_root,
        folders,
    })
}

fn walk_folder(
    repo_root: &Path,
    folder_abs: &Path,
    config: &Config,
    ignore: &IgnoreMatcher,
    includes: &GlobSet,
    folders: &mut BTreeMap<PathBuf, FolderInfo>,
) -> Result<(), ArchivistError> {
    let mut entries: Vec<_> = fs::read_dir(folder_abs)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());

    let mut direct_files = Vec::new();
    let mut stub_files = Vec::new();
    let mut subfolders = Vec::new();
    let is_stubs = folder_abs
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("stubs"));

    for entry in entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x0400 != 0 {
            continue;
        }
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = path.strip_prefix(repo_root).unwrap_or(&path);
        let rel_str = normalize_rel_path(rel);
        if meta.is_dir() {
            if ignore.is_ignored(&rel_str, true) {
                continue;
            }
            subfolders.push(path.clone());
            walk_folder(repo_root, &path, config, ignore, includes, folders)?;
            continue;
        }
        if !meta.is_file() || ignore.is_ignored(&rel_str, false) {
            continue;
        }
        if entry.file_name().to_str() == Some(config.index_file.as_str()) {
            continue;
        }
        if !includes.is_empty() && !includes.is_match(&rel_str) {
            continue;
        }
        if is_stubs {
            stub_files.push(path);
        } else {
            direct_files.push(path);
        }
    }

    folders.insert(
        folder_abs.to_path_buf(),
        FolderInfo {
            path: folder_abs.to_path_buf(),
            index_path: crate::pathutil::verify_no_symlink_components(
                folder_abs,
                Path::new(&config.index_file),
            )?,
            direct_files,
            stub_files,
            subfolders,
            is_stubs,
        },
    );
    Ok(())
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, ArchivistError> {
    let mut builder = GlobSetBuilder::new();
    for raw in patterns {
        let pat = raw.trim().replace('\\', "/");
        if pat.is_empty() {
            continue;
        }
        let glob = Glob::new(&pat).map_err(|err| {
            ArchivistError::InvalidConfig(format!("invalid include pattern '{pat}': {err}"))
        })?;
        builder.add(glob);
    }
    builder
        .build()
        .map_err(|err| ArchivistError::InvalidConfig(err.to_string()))
}
