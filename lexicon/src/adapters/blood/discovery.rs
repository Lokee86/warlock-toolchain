//! Repository discovery for Blood: file inventory, package assignment, and
//! structural facts (repository, directory, file, package module, depends-on).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::Value;

use crate::IgnorePolicy;

use super::facts::{Facts, stable_id};
use super::manifest::{self, Manifest};
use super::model::{DependencySource, ManifestDependencyEntry, PackageManifest, WorkspaceManifest};
use super::paths::{normalize_path, relative_path};

#[derive(Debug)]
pub(crate) struct Package {
    /// Normalized repo-relative directory containing `package.blood` (`"."` at
    /// the repository root or for the implicit root package).
    pub(crate) dir: String,
    /// Package name from the manifest, else the directory basename.
    pub(crate) name: String,
    /// Canonical identity (`pkg:{dir}`).
    pub(crate) canonical: String,
    pub(crate) node_id: String,
    pub(crate) manifest: Option<PackageManifest>,
    /// Repo-relative path of `package.blood` when present.
    pub(crate) manifest_rel: Option<String>,
    /// Repo-relative owned file paths (sources, manifests, lock), sorted.
    pub(crate) files: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct Discovery {
    /// Repository display name (directory basename, never an absolute path).
    pub(crate) repository: String,
    /// Packages sorted by directory.
    pub(crate) packages: Vec<Package>,
    /// Repo-relative file path → package index.
    pub(crate) package_of: BTreeMap<String, usize>,
    /// Absolute path → repo-relative normalized path.
    pub(crate) relative: BTreeMap<PathBuf, String>,
    /// `.blood` source files (excludes manifests and `package.lock`), sorted.
    pub(crate) sources: Vec<PathBuf>,
    /// Manifest files that failed to parse cleanly.
    pub(crate) manifest_errors: Vec<String>,
}

pub(crate) fn discover(repo: &Path, policy: &IgnorePolicy) -> Result<Discovery> {
    let files = super::paths::collect_files(repo, policy)?;
    let repository = repo
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("repository")
        .to_string();

    let relative: BTreeMap<PathBuf, String> = files
        .iter()
        .map(|path| (path.clone(), relative_path(repo, path)))
        .collect();

    let (sources, manifests, manifest_errors) = parse_manifests(&files, &relative);

    // Package directories: every directory containing a package.blood, every
    // directory listed in a workspace.blood `members` list (member packages may
    // lack a manifest), plus the implicit root package for files with no
    // enclosing package directory.
    let mut package_dirs: BTreeSet<String> = BTreeSet::new();
    for (rel, parsed) in &manifests {
        match parsed {
            Manifest::Package(_) => {
                package_dirs.insert(
                    Path::new(rel)
                        .parent()
                        .map(normalize_path)
                        .unwrap_or_else(|| ".".to_string()),
                );
            }
            Manifest::Workspace(workspace) => {
                let base = Path::new(rel)
                    .parent()
                    .map(normalize_path)
                    .unwrap_or_else(|| ".".to_string());
                for member in &workspace.members {
                    let dir = normalize_path(&Path::new(&base).join(member));
                    if !dir.is_empty() {
                        package_dirs.insert(dir);
                    }
                }
            }
        }
    }

    let mut package_files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in &files {
        let rel = relative[path].clone();
        let dir = nearest_package_dir(&rel, &package_dirs);
        package_files.entry(dir).or_default().push(rel);
    }

    let packages = build_packages(&package_files, &manifests, &repository);

    let mut package_of = BTreeMap::new();
    for path in &files {
        let rel = relative[path].clone();
        let dir = nearest_package_dir(&rel, &package_dirs);
        let index = packages
            .iter()
            .position(|package| package.dir == dir)
            .unwrap_or(0);
        package_of.insert(rel, index);
    }

    Ok(Discovery {
        repository,
        packages,
        package_of,
        relative,
        sources,
        manifest_errors,
    })
}

/// Splits discovered files into `.blood` sources and parsed manifests;
/// unparseable or unreadable manifests produce fallback manifests plus an
/// entry in the error list.
fn parse_manifests(
    files: &[PathBuf],
    relative: &BTreeMap<PathBuf, String>,
) -> (Vec<PathBuf>, Vec<(String, Manifest)>, Vec<String>) {
    let mut sources = Vec::new();
    let mut manifests = Vec::new();
    let mut manifest_errors = Vec::new();
    for path in files {
        let rel = relative[path].clone();
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        if name == "package.lock" {
            continue;
        }
        if name == "workspace.blood" || name == "package.blood" {
            let parsed = fs::read_to_string(path)
                .ok()
                .and_then(|text| manifest::parse(&text));
            if parsed.as_ref().is_some_and(|(_, has_error)| *has_error) {
                manifest_errors.push(rel.clone());
            }
            let manifest = match parsed.map(|(manifest, _)| manifest) {
                Some(manifest) => manifest,
                None => {
                    manifest_errors.push(rel.clone());
                    if name == "workspace.blood" {
                        Manifest::Workspace(WorkspaceManifest {
                            members: Vec::new(),
                        })
                    } else {
                        Manifest::Package(PackageManifest::default())
                    }
                }
            };
            manifests.push((rel, manifest));
            continue;
        }
        if name.ends_with(".blood") {
            sources.push(path.clone());
        }
    }
    (sources, manifests, manifest_errors)
}

/// Builds one `Package` per package directory, sorted by directory.
fn build_packages(
    package_files: &BTreeMap<String, Vec<String>>,
    manifests: &[(String, Manifest)],
    repository: &str,
) -> Vec<Package> {
    let manifest_at: BTreeMap<&str, &PackageManifest> = manifests
        .iter()
        .filter_map(|(rel, parsed)| match parsed {
            Manifest::Package(pkg) => Some((rel.as_str(), pkg)),
            Manifest::Workspace(_) => None,
        })
        .collect();

    let mut packages = Vec::new();
    for (dir, owned) in package_files {
        let manifest_rel = if dir == "." {
            "package.blood".to_string()
        } else {
            format!("{dir}/package.blood")
        };
        let manifest = manifest_at
            .get(manifest_rel.as_str())
            .map(|pkg| (*pkg).clone());
        let name = manifest
            .as_ref()
            .and_then(|pkg| pkg.name.clone())
            .or_else(|| {
                if dir == "." {
                    Some(repository.to_string())
                } else {
                    Path::new(dir)
                        .file_name()
                        .and_then(|value| value.to_str())
                        .map(str::to_string)
                }
            })
            .unwrap_or_else(|| dir.clone());
        let canonical = format!("pkg:{dir}");
        packages.push(Package {
            dir: dir.clone(),
            name,
            node_id: stable_id("module", &canonical),
            canonical,
            manifest,
            manifest_rel: owned
                .iter()
                .find(|file| file.ends_with("package.blood"))
                .cloned(),
            files: owned.clone(),
        });
    }
    packages.sort_by(|left, right| left.dir.cmp(&right.dir));
    packages
}

/// Nearest ancestor directory (including the file's own directory) that owns a
/// `package.blood`. Subdirectories with their own `package.blood` are child
/// packages; plain subfolders stay in the parent package.
fn nearest_package_dir(relative_file: &str, package_dirs: &BTreeSet<String>) -> String {
    let mut dir = Path::new(relative_file)
        .parent()
        .map(normalize_path)
        .unwrap_or_else(|| ".".to_string());
    loop {
        if package_dirs.contains(&dir) {
            return dir;
        }
        if dir == "." || dir.is_empty() {
            // No enclosing manifest: the implicit root package.
            return ".".to_string();
        }
        dir = Path::new(&dir)
            .parent()
            .map(normalize_path)
            .unwrap_or_else(|| ".".to_string());
    }
}

/// Emits repository, directory, file, package-module, and depends-on records.
pub(crate) fn emit_structure(
    facts: &mut Facts,
    discovery: &Discovery,
    file_content_ids: &BTreeMap<String, String>,
) {
    let repo_id = facts.add_node(
        "repository",
        &discovery.repository,
        &discovery.repository,
        ".",
        &discovery.repository,
        None,
        None,
        None,
        Default::default(),
    );

    // Directory nodes for every directory containing a discovered file.
    let mut directories = BTreeSet::new();
    for relative in discovery.relative.values() {
        let mut current = Path::new(relative).parent();
        while let Some(dir) = current {
            if dir.as_os_str().is_empty() || dir == Path::new(".") {
                break;
            }
            directories.insert(dir.to_path_buf());
            current = dir.parent();
        }
    }
    for directory in &directories {
        let relative = normalize_path(directory);
        let name = directory
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(&relative);
        let id = facts.add_node(
            "directory",
            &relative,
            name,
            &relative,
            &relative,
            None,
            None,
            None,
            Default::default(),
        );
        let parent_id = directory
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| stable_id("directory", &normalize_path(path)))
            .unwrap_or_else(|| repo_id.clone());
        facts.add_edge(&parent_id, &id, "contains", None, None);
    }

    for relative in discovery.relative.values() {
        let name = Path::new(relative)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(relative);
        let file_id = facts.add_node(
            "file",
            relative,
            name,
            relative,
            relative,
            Some(relative.as_str()),
            file_content_ids.get(relative).cloned(),
            None,
            Default::default(),
        );
        let parent_id = Path::new(relative)
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| stable_id("directory", &normalize_path(path)))
            .unwrap_or_else(|| repo_id.clone());
        facts.add_edge(&parent_id, &file_id, "contains", None, None);
    }

    // Manifests that failed to parse cleanly get honest unresolved evidence.
    for relative in &discovery.manifest_errors {
        let file_id = stable_id("file", relative);
        facts.add_unresolved(
            &file_id,
            "defines",
            &format!("Blood manifest {relative} could not be fully parsed"),
            "unsupported-form",
            None,
            Some(relative.as_str()),
            None,
            None,
        );
    }

    emit_packages(facts, discovery, &repo_id);
}

/// Emits package module nodes, file membership, and depends-on edges.
fn emit_packages(facts: &mut Facts, discovery: &Discovery, repo_id: &str) {
    // A present key with no unique target is different from an external name.
    let mut package_by_name: BTreeMap<&str, Option<&Package>> = BTreeMap::new();
    let mut package_by_dir: BTreeMap<&str, &Package> = BTreeMap::new();
    for package in &discovery.packages {
        package_by_name
            .entry(package.name.as_str())
            .and_modify(|target| *target = None)
            .or_insert(Some(package));
        package_by_dir
            .entry(package.dir.as_str())
            .or_insert(package);
    }
    for package in &discovery.packages {
        let mut attributes = BTreeMap::new();
        attributes.insert("blood_kind".into(), Value::String("package".into()));
        if package.manifest.is_none() {
            attributes.insert("inferred".into(), Value::Bool(true));
        }
        if let Some(entry) = package.manifest.as_ref().and_then(|m| m.entry.as_ref()) {
            attributes.insert("entry".into(), Value::String(entry.clone()));
        }
        let module_id = facts.add_node(
            "module",
            &package.canonical,
            &package.name,
            &package.dir,
            &package.name,
            None,
            None,
            None,
            attributes,
        );
        facts.add_edge(repo_id, &module_id, "contains", None, None);
        for file in &package.files {
            let file_id = stable_id("file", file);
            facts.add_edge(&module_id, &file_id, "contains", None, None);
        }
        if let Some(manifest) = &package.manifest {
            emit_dep_edges(
                facts,
                package,
                manifest,
                &module_id,
                &package_by_name,
                &package_by_dir,
            );
        }
    }
}

struct DepTarget {
    id: String,
    local: bool,
    path: bool,
}

/// Emits `depends-on` edges for a package manifest's `deps`/`test_deps`,
/// following the shared dependency contract.
fn emit_dep_edges(
    facts: &mut Facts,
    package: &Package,
    manifest: &PackageManifest,
    module_id: &str,
    package_by_name: &BTreeMap<&str, Option<&Package>>,
    package_by_dir: &BTreeMap<&str, &Package>,
) {
    let owner = package.manifest_rel.as_deref();
    for (entries, section, category) in [
        (&manifest.deps, "deps", "runtime"),
        (&manifest.test_deps, "test_deps", "test"),
    ] {
        for entry in entries {
            let dependency = match entry {
                ManifestDependencyEntry::Declared(dependency) => dependency,
                ManifestDependencyEntry::Unsupported {
                    expression,
                    candidate_name,
                } => {
                    facts.add_unresolved(
                        module_id,
                        "depends-on",
                        expression,
                        "unsupported-form",
                        None,
                        owner,
                        candidate_name.clone(),
                        None,
                    );
                    continue;
                }
            };
            let resolved = match &dependency.source {
                None => match package_by_name.get(dependency.name.as_str()) {
                    Some(Some(target)) => DepTarget {
                        id: target.node_id.clone(),
                        local: true,
                        path: false,
                    },
                    Some(None) => {
                        facts.add_unresolved(
                            module_id,
                            "depends-on",
                            &dependency.name,
                            "ambiguous-target",
                            None,
                            owner,
                            Some(dependency.name.clone()),
                            None,
                        );
                        continue;
                    }
                    None => DepTarget {
                        id: external_package(facts, &dependency.name),
                        local: false,
                        path: false,
                    },
                },
                Some(DependencySource::Blood | DependencySource::Git) => DepTarget {
                    id: external_package(facts, &dependency.name),
                    local: false,
                    path: false,
                },
                Some(DependencySource::Path(path)) => {
                    match local_path_target(
                        facts,
                        package,
                        &dependency.name,
                        path,
                        package_by_dir,
                        module_id,
                        owner,
                    ) {
                        Some(target) => target,
                        None => continue,
                    }
                }
            };
            let mut attributes = BTreeMap::new();
            attributes.insert(
                "category".into(),
                Value::String(if resolved.local { "local" } else { category }.into()),
            );
            attributes.insert("constraint".into(), Value::String(String::new()));
            attributes.insert("source".into(), Value::String(section.into()));
            attributes.insert("optional".into(), Value::Bool(false));
            attributes.insert("dev".into(), Value::Bool(section == "test_deps"));
            attributes.insert("build".into(), Value::Bool(false));
            attributes.insert("peer".into(), Value::Bool(false));
            attributes.insert("path".into(), Value::Bool(resolved.path));
            facts.add_edge_with_attributes(
                module_id,
                &resolved.id,
                "depends-on",
                None,
                owner,
                attributes,
            );
        }
    }
}

fn local_path_target(
    facts: &mut Facts,
    package: &Package,
    name: &str,
    path: &str,
    package_by_dir: &BTreeMap<&str, &Package>,
    module_id: &str,
    owner: Option<&str>,
) -> Option<DepTarget> {
    let Some(dir) = resolve_local_path(&package.dir, path) else {
        facts.add_unresolved(
            module_id,
            "depends-on",
            path,
            "unsupported-form",
            None,
            owner,
            Some(name.to_string()),
            None,
        );
        return None;
    };
    match package_by_dir.get(dir.as_str()) {
        Some(target) => Some(DepTarget {
            id: target.node_id.clone(),
            local: true,
            path: true,
        }),
        None => {
            facts.add_unresolved(
                module_id,
                "depends-on",
                path,
                "missing-target",
                None,
                owner,
                Some(name.to_string()),
                None,
            );
            None
        }
    }
}

/// Lexically resolves a package-relative `.Path` source against the package
/// directory, rejecting absolute paths and paths escaping the repository.
fn resolve_local_path(package_dir: &str, path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.is_empty() || path.starts_with('/') || path.contains(':') {
        return None;
    }
    let mut components: Vec<&str> = Vec::new();
    if package_dir != "." && !package_dir.is_empty() {
        components.extend(package_dir.split('/').filter(|part| !part.is_empty()));
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                components.pop()?;
            }
            part => components.push(part),
        }
    }
    Some(if components.is_empty() {
        ".".to_string()
    } else {
        components.join("/")
    })
}

/// Synthetic external package target, following the shared
/// `dependency:<ecosystem>:<name>` / `@dependencies/<ecosystem>/` convention.
fn external_package(facts: &mut Facts, name: &str) -> String {
    let mut attributes = BTreeMap::new();
    attributes.insert(
        "blood_kind".into(),
        Value::String("external-package".into()),
    );
    attributes.insert("external".into(), Value::Bool(true));
    facts.add_node(
        "module",
        &format!("dependency:blood:{name}"),
        name,
        &format!("@dependencies/blood/{name}"),
        name,
        None,
        None,
        None,
        attributes,
    )
}
