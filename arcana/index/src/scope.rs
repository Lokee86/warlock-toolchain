use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::languages::path_evidence;
use crate::repository::IgnorePolicy;

pub fn build_analysis_scope(
    source_root: &Path,
    temporary_root: &Path,
    language: &str,
    context_files: &[String],
) -> Result<PathBuf, std::io::Error> {
    // The staged root keeps the real repository's basename: adapters derive
    // the synthetic repository node (name and identity) from it, so scoped
    // output must match a full analysis of the same repository.
    let repository = temporary_root.join(language).join(
        source_root
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("source")),
    );
    if let Some(parent) = repository.parent() {
        match fs::remove_dir_all(parent) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }

    fs::create_dir_all(&repository)?;
    let root = source_root.canonicalize()?;
    let destination = repository.canonicalize()?;
    let policy = IgnorePolicy::load(&root).map_err(std::io::Error::other)?;
    let mut selected: BTreeSet<String> = context_files
        .iter()
        .map(|path| path.replace('\\', "/"))
        .collect();
    expand_semantic_units(&root, &policy, language, &mut selected)?;
    if language == "rust" {
        // Keep target roots for every mirrored manifest so cargo metadata
        // preserves the full repository's multi-package identity.
        walk_scope_files(&root, &destination, &policy, false, |path, relative| {
            if path.file_name().is_some_and(|name| name == "Cargo.toml")
                && let Some(parent) = relative.parent()
            {
                include_rust_crate_roots(&root, parent, &mut selected);
            }
            Ok(())
        })?;
    }
    stage_sources(&root, &destination, &policy, language, &mut selected)?;
    Ok(repository)
}

fn stage_sources(
    root: &Path,
    destination: &Path,
    policy: &IgnorePolicy,
    language: &str,
    selected: &mut BTreeSet<String>,
) -> std::io::Result<()> {
    // Python resolves imports against the repository's module names and
    // emits directory facts even for folders containing no Python source.
    let python = language == "python";
    let mut modules = BTreeSet::new();
    walk_scope_files(root, destination, policy, python, |path, relative| {
        let normalized = relative
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        if python && extension_eq(&normalized, "py") {
            modules.insert(normalized);
        } else if selected.contains(&normalized) || language_config(language, &normalized) {
            copy_file(path, &destination.join(relative))?;
        }
        Ok(())
    })?;
    if python {
        lexicon::adapters::python::expand_context(root, &modules, selected)?;
        for relative in modules.intersection(selected) {
            copy_file(&root.join(relative), &destination.join(relative))?;
        }
    }
    Ok(())
}

fn expand_semantic_units(
    root: &Path,
    policy: &IgnorePolicy,
    language: &str,
    selected: &mut BTreeSet<String>,
) -> Result<(), std::io::Error> {
    let seeds: Vec<String> = selected.iter().cloned().collect();
    match language {
        "go" => {
            let mut visited = BTreeSet::new();
            for path in seeds {
                if extension_eq(&path, "go") {
                    let directory = Path::new(&path).parent().unwrap_or(Path::new(""));
                    if visited.insert(directory.to_path_buf()) {
                        include_directory_sources(root, directory, "go", selected)?;
                    }
                }
            }
        }
        "rust" => {
            let mut has_standalone_sources = false;
            for path in seeds {
                if extension_eq(&path, "rs") {
                    let directory = Path::new(&path).parent().unwrap_or(Path::new(""));
                    let crate_root = nearest_config(root, directory, "Cargo.toml");
                    include_rust_module_spine(root, &crate_root, Path::new(&path), selected);
                    has_standalone_sources |= crate_root == Path::new(".");
                }
            }
            // Sources without a manifest still need conventional crate roots.
            if has_standalone_sources {
                include_rust_crate_roots(root, Path::new("."), selected);
            }
        }
        "blood" => {
            for path in seeds {
                if extension_eq(&path, "blood") {
                    let directory = Path::new(&path).parent().unwrap_or(Path::new(""));
                    let package_root = nearest_config(root, directory, "package.blood");
                    include_blood_package(root, policy, &package_root, selected)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Includes every `.blood` source and manifest inside a Blood package directory,
/// stopping at child directories that declare their own `package.blood` (those
/// are separate child packages).
fn include_blood_package(
    root: &Path,
    policy: &IgnorePolicy,
    package_dir: &Path,
    selected: &mut BTreeSet<String>,
) -> Result<(), std::io::Error> {
    let mut stack = vec![package_dir.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let mut entries = fs::read_dir(root.join(&directory))?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let ty = entry.file_type()?;
            if policy.ignored_direct_child(
                &entry.path(),
                &entry.file_name().to_string_lossy(),
                ty.is_dir(),
            ) {
                continue;
            }
            if ty.is_dir() {
                // Child packages are separate semantic units.
                if entry.path().join("package.blood").is_file() {
                    continue;
                }
                stack.push(directory.join(entry.file_name()));
            } else if ty.is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if extension_eq(&name, "blood") || name == "package.lock" {
                    selected.insert(
                        directory
                            .join(entry.file_name())
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
    }
    Ok(())
}

fn walk_scope_files(
    source_root: &Path,
    destination: &Path,
    policy: &IgnorePolicy,
    python: bool,
    mut visit: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut stack = vec![source_root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let ty = entry.file_type()?;
            // Callers may stage under an otherwise visible checkout directory.
            if path == destination
                || policy.ignored_direct_child(
                    &path,
                    &entry.file_name().to_string_lossy(),
                    ty.is_dir(),
                )
            {
                continue;
            }
            if ty.is_dir() {
                if !python || mirror_python_directory(source_root, destination, &path)? {
                    stack.push(path);
                }
            } else if ty.is_file() {
                let relative = path
                    .strip_prefix(source_root)
                    .expect("walked path must remain beneath source root");
                visit(&path, relative)?;
            }
        }
    }
    Ok(())
}

fn mirror_python_directory(root: &Path, destination: &Path, path: &Path) -> std::io::Result<bool> {
    let name = path.file_name().expect("directory entry").to_string_lossy();
    if lexicon::adapters::python::excluded_directory(&name) {
        return Ok(false);
    }
    if !destination.starts_with(path) {
        let relative = path.strip_prefix(root).expect("walked directory");
        fs::create_dir_all(destination.join(relative))?;
    }
    Ok(true)
}

fn include_directory_sources(
    root: &Path,
    relative_dir: &Path,
    extension: &str,
    selected: &mut BTreeSet<String>,
) -> Result<(), std::io::Error> {
    let mut entries = fs::read_dir(root.join(relative_dir))?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        if !entry.file_type()?.is_dir()
            && entry
                .path()
                .extension()
                .is_some_and(|value| value.to_string_lossy().eq_ignore_ascii_case(extension))
        {
            selected.insert(
                relative_dir
                    .join(entry.file_name())
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    Ok(())
}

fn include_rust_module_spine(
    root: &Path,
    crate_root: &Path,
    file: &Path,
    selected: &mut BTreeSet<String>,
) {
    let mut current = file.parent();
    while let Some(dir) = current {
        for candidate in [dir.join("mod.rs"), dir.with_extension("rs")] {
            if !candidate.as_os_str().is_empty() && root.join(&candidate).is_file() {
                selected.insert(candidate.to_string_lossy().replace('\\', "/"));
            }
        }
        if dir == crate_root || dir.as_os_str().is_empty() {
            break;
        }
        current = dir.parent();
    }
}

fn include_rust_crate_roots(root: &Path, crate_root: &Path, selected: &mut BTreeSet<String>) {
    let base = if crate_root == Path::new(".") {
        PathBuf::new()
    } else {
        crate_root.to_path_buf()
    };
    for rel in ["src/lib.rs", "src/main.rs", "lib.rs", "main.rs", "build.rs"] {
        let candidate = base.join(rel);
        if root.join(&candidate).is_file() {
            selected.insert(candidate.to_string_lossy().replace('\\', "/"));
        }
    }
    let manifest_path = root.join(&base).join("Cargo.toml");
    if let Ok(content) = fs::read_to_string(&manifest_path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("path") {
                let rest = rest.trim_start();
                if let Some(rest) = rest.strip_prefix('=') {
                    let value = rest.trim().trim_matches('"').trim_matches('\'');
                    if value.ends_with(".rs") {
                        let candidate = base.join(value);
                        if root.join(&candidate).is_file() {
                            selected.insert(candidate.to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
            }
        }
    }
}

fn nearest_config(root: &Path, relative_dir: &Path, name: &str) -> PathBuf {
    let mut current = relative_dir.to_path_buf();
    loop {
        if root.join(&current).join(name).is_file() {
            return current;
        }
        if !current.pop() {
            return PathBuf::from(".");
        }
    }
}

fn language_config(language: &str, path: &str) -> bool {
    path_evidence(path)
        .iter()
        .any(|candidate| candidate.adapter == language && candidate.configuration)
}

fn extension_eq(path: &str, expected: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|value| value.to_string_lossy().eq_ignore_ascii_case(expected))
}

fn copy_file(source: &Path, destination: &Path) -> Result<(), std::io::Error> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::hard_link(source, destination).is_err() {
        fs::copy(source, destination)?;
    }
    Ok(())
}
