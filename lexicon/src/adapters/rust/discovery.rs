use crate::IgnorePolicy;
use crate::adapters::rust::contract::{content_id, stable_id};
use crate::adapters::rust::model::Context;
use crate::adapters::rust::paths::{
    comparable_path, is_excluded, normalize_path, relative_path, source_path_for,
};
use anyhow::{Context as AnyhowContext, Result, bail};
use cargo_metadata::{Metadata, MetadataCommand, Package, Target};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Cargo projects that loaded, plus manifests whose `cargo metadata` failed.
pub(crate) type LoadedMetadata = (Vec<Metadata>, Vec<PathBuf>);

/// Loads every retained Cargo project. A nested manifest that Cargo cannot
/// load, such as a fixture inside a workspace that does not list it, is
/// returned as unloadable instead of aborting the scan. A repository-root
/// manifest failure stays fatal, as does a scan where no manifest loads.
#[cfg(test)]
fn load_metadata(repo: &Path, policy: &IgnorePolicy) -> Result<LoadedMetadata> {
    load_metadata_with_cancel(repo, policy, &|| false)
}

pub(super) fn load_metadata_with_cancel(
    repo: &Path,
    policy: &IgnorePolicy,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<LoadedMetadata> {
    let manifests = metadata_manifests(repo, policy)?;
    let accepted_manifests: BTreeSet<String> = manifests
        .iter()
        .map(|manifest| {
            let canonical = fs::canonicalize(manifest).unwrap_or_else(|_| manifest.clone());
            manifest_key(&canonical)
        })
        .collect();

    let mut covered_manifests = BTreeSet::new();
    let mut projects = Vec::new();
    let mut unloadable = Vec::new();
    let mut first_error = None;
    let mut loaded_any = false;
    let mut index = 0usize;
    while index < manifests.len() {
        let depth = manifests[index].components().count();
        let mut batch = Vec::new();
        while index < manifests.len() && manifests[index].components().count() == depth {
            let manifest = &manifests[index];
            let canonical = fs::canonicalize(manifest).unwrap_or_else(|_| manifest.clone());
            if !covered_manifests.contains(&manifest_key(&canonical)) {
                batch.push(manifest.clone());
            }
            index += 1;
        }
        if batch.is_empty() {
            continue;
        }
        let batch_results = metadata_batch(&batch, cancelled)?;
        if cancelled() {
            bail!("cargo metadata cancelled");
        }
        for (manifest, result) in batch.into_iter().zip(batch_results) {
            let mut metadata = match result {
                Ok(metadata) => {
                    loaded_any = true;
                    metadata
                }
                Err(error) => {
                    if manifest.parent() == Some(repo) {
                        return Err(error);
                    }
                    first_error.get_or_insert(error);
                    unloadable.push(manifest);
                    continue;
                }
            };
            metadata.packages.retain(|package| {
                let package_manifest = PathBuf::from(package.manifest_path.as_std_path());
                let package_manifest =
                    fs::canonicalize(&package_manifest).unwrap_or(package_manifest);
                let key = manifest_key(&package_manifest);
                covered_manifests.insert(key.clone());
                accepted_manifests.contains(&key)
            });
            if !metadata.packages.is_empty() {
                projects.push(metadata);
            }
        }
    }
    if !loaded_any && let Some(error) = first_error {
        return Err(error);
    }
    Ok((projects, unloadable))
}

fn metadata_manifests(repo: &Path, policy: &IgnorePolicy) -> Result<Vec<PathBuf>> {
    let mut manifests = Vec::new();
    collect_manifests(repo, repo, policy, &mut manifests)?;
    if manifests.is_empty() {
        bail!("no Cargo.toml found under {}", repo.display());
    }
    manifests.sort_by(|left, right| {
        left.components()
            .count()
            .cmp(&right.components().count())
            .then_with(|| left.cmp(right))
    });
    Ok(manifests)
}

fn metadata_batch(
    batch: &[PathBuf],
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<Result<Metadata>>> {
    if let [manifest] = batch {
        return Ok(vec![exec_cargo_metadata(manifest, cancelled)]);
    }
    let workers = batch
        .len()
        .min(
            std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1),
        )
        .clamp(1, 8);
    let mut ordered: Vec<Option<Result<Metadata>>> = (0..batch.len()).map(|_| None).collect();
    let mut buckets: Vec<Vec<(usize, &Path)>> = (0..workers).map(|_| Vec::new()).collect();
    for (slot, manifest) in batch.iter().enumerate() {
        buckets[slot % workers].push((slot, manifest.as_path()));
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = buckets
            .into_iter()
            .map(|bucket| {
                scope.spawn(move || {
                    bucket
                        .into_iter()
                        .map(|(slot, path)| (slot, exec_cargo_metadata(path, cancelled)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for handle in handles {
            for (slot, metadata) in handle
                .join()
                .map_err(|_| anyhow::anyhow!("cargo metadata worker panicked"))?
            {
                ordered[slot] = Some(metadata);
            }
        }
        Ok::<_, anyhow::Error>(())
    })?;
    Ok(ordered.into_iter().flatten().collect())
}

fn manifest_key(path: &Path) -> String {
    if path.to_str().is_some() {
        comparable_path(path)
    } else {
        // Debug escaping of OsStr preserves invalid native bytes. Unlike a
        // real manifest path the quoted form never ends with Cargo.toml.
        format!("{:?}", path.as_os_str())
    }
}

/// Records each unloadable manifest as explicit degradation evidence. Only the
/// repository-relative path is kept so snapshots stay machine-independent.
pub(crate) fn add_unloadable_manifests(context: &mut Context, manifests: &[PathBuf]) {
    let repository = stable_id("rust", "repository", &context.repository);
    for manifest in manifests {
        // This is diagnostic text, not a node or span path. Preserve Unix
        // backslashes so a failed manifest cannot name a healthy sibling.
        let path = manifest
            .strip_prefix(&context.repo)
            .map(|relative| {
                if relative.to_str().is_some() {
                    super::paths::filesystem_path(relative)
                } else {
                    manifest_key(relative)
                }
            })
            .unwrap_or_else(|_| relative_path(&context.repo, manifest));
        context.facts.add_unresolved(
            &repository,
            "contains",
            &path,
            "compiler-analysis-failed",
            None,
        );
    }
}

pub(super) fn selected_cargo() -> Option<PathBuf> {
    let program = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    super::super::fingerprint::find_executable(Path::new(&program))
}

fn exec_cargo_metadata(manifest: &Path, cancelled: &dyn Fn() -> bool) -> Result<Metadata> {
    #[cfg(windows)]
    let cargo_manifest = cargo_manifest_path(manifest);
    #[cfg(not(windows))]
    let cargo_manifest = manifest;
    let mut command = MetadataCommand::new();
    if let Some(cargo) = selected_cargo() {
        command.cargo_path(cargo);
    }
    command.manifest_path(cargo_manifest).no_deps();
    let output = super::super::frontend::process::output(command.cargo_command(), cancelled)
        .with_context(|| format!("cargo metadata failed for {}", manifest.display()))?;
    if !output.status.success() {
        bail!(
            "cargo metadata failed for {}: {}",
            manifest.display(),
            String::from_utf8(output.stderr)?
        );
    }
    let stdout = std::str::from_utf8(&output.stdout)?;
    let metadata = stdout
        .lines()
        .find(|line| line.starts_with('{'))
        .context("cargo metadata returned no JSON")?;
    MetadataCommand::parse(metadata)
        .with_context(|| format!("cargo metadata failed for {}", manifest.display()))
}

#[cfg(windows)]
fn cargo_manifest_path(manifest: &Path) -> PathBuf {
    use std::ffi::OsString;
    use std::path::{Component, Prefix};

    let mut components = manifest.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return manifest.to_path_buf();
    };
    // Cargo can omit implicit path-dependent members when its manifest path
    // has a Windows verbatim prefix, even though it can open the file.
    let mut path = match prefix.kind() {
        Prefix::VerbatimDisk(letter) => PathBuf::from(format!("{}:", char::from(letter))),
        Prefix::VerbatimUNC(server, share) => {
            let mut unc = OsString::from(r"\\");
            unc.push(server);
            unc.push(r"\");
            unc.push(share);
            PathBuf::from(unc)
        }
        _ => return manifest.to_path_buf(),
    };
    path.push(components.as_path());
    path
}

fn collect_manifests(
    root: &Path,
    directory: &Path,
    policy: &IgnorePolicy,
    output: &mut Vec<PathBuf>,
) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if file_type.is_dir() {
            if !is_excluded(root, &path)
                && !policy.ignored_direct_child(&path, name_str.as_ref(), true)
            {
                collect_manifests(root, &path, policy, output)?;
            }
        } else if file_type.is_file()
            && name_str.as_ref() == "Cargo.toml"
            && !policy.ignored_direct_child(&path, name_str.as_ref(), false)
        {
            output.push(path);
        }
    }
    Ok(())
}

pub(crate) fn metadata_packages(metadata: &[Metadata]) -> Vec<Package> {
    let mut packages = BTreeMap::new();
    for project in metadata {
        for package in &project.packages {
            let manifest = PathBuf::from(package.manifest_path.as_std_path());
            packages
                .entry(comparable_path(&manifest))
                .or_insert_with(|| package.clone());
        }
    }
    packages.into_values().collect()
}

fn is_analyzable_target_kind(kind: &str) -> bool {
    matches!(
        kind,
        "lib"
            | "rlib"
            | "dylib"
            | "cdylib"
            | "staticlib"
            | "proc-macro"
            | "bin"
            | "example"
            | "test"
            | "bench"
            | "custom-build"
    )
}

fn is_importable_library(target: &Target) -> bool {
    let library_kind =
        |kind: &String| matches!(kind.as_str(), "lib" | "rlib" | "dylib" | "proc-macro");
    target.kind.iter().any(library_kind) && target.crate_types.iter().any(library_kind)
}

fn is_library_target(target: &Target) -> bool {
    let library_kind = |kind: &String| {
        matches!(
            kind.as_str(),
            "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" | "proc-macro"
        )
    };
    target.kind.iter().any(library_kind) && target.crate_types.iter().any(library_kind)
}

fn target_kind_key(target: &Target) -> String {
    let mut kinds: Vec<String> = target
        .kind
        .iter()
        .map(|kind| kind.to_ascii_lowercase())
        .collect();
    kinds.sort();
    kinds.dedup();
    if kinds.is_empty() {
        "crate".into()
    } else {
        kinds.join("+")
    }
}

fn target_priority(target: &Target) -> u8 {
    if is_library_target(target) {
        0
    } else if target.is_bin() {
        1
    } else {
        2
    }
}

fn target_identities(package: &Package) -> Vec<(String, Target)> {
    let mut targets: Vec<Target> = package
        .targets
        .iter()
        .filter(|target| {
            target
                .kind
                .iter()
                .any(|kind| is_analyzable_target_kind(kind.as_str()))
        })
        .cloned()
        .collect();
    targets.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| target_priority(left).cmp(&target_priority(right)))
            .then_with(|| target_kind_key(left).cmp(&target_kind_key(right)))
            .then_with(|| left.src_path.as_str().cmp(right.src_path.as_str()))
            .then_with(|| left.kind.cmp(&right.kind))
    });
    let mut used = BTreeSet::new();
    let mut identities = Vec::with_capacity(targets.len());
    for target in targets {
        let base = format!("{}::{}", package.name, target.name);
        let mut qn = base.clone();
        if !used.insert(qn.clone()) {
            let kind = target_kind_key(&target);
            qn = format!("{base}@{kind}");
            let mut ordinal = 2usize;
            while !used.insert(qn.clone()) {
                qn = format!("{base}@{kind}-{ordinal}");
                ordinal += 1;
            }
        }
        identities.push((qn, target));
    }
    identities
}

pub(crate) fn repository_identity(repo: &Path, metadata: &[Metadata]) -> String {
    let packages = metadata_packages(metadata);
    if packages.len() == 1 {
        return packages[0].name.clone();
    }
    repo.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("repository")
        .to_string()
}

pub(crate) fn add_repository_and_files(context: &mut Context) {
    let repo_id = context.facts.add_node(
        "rust",
        "repository",
        &context.repository,
        &context.repository,
        ".",
        &context.repository,
        None,
        None,
        Default::default(),
    );
    let mut directories = BTreeSet::new();
    for source in context.sources.values() {
        let mut current = Path::new(source.relative.as_str()).parent();
        while let Some(path) = current {
            if path.as_os_str().is_empty() || path == Path::new(".") {
                break;
            }
            directories.insert(path.to_path_buf());
            current = path.parent();
        }
    }
    for directory in directories {
        let relative = normalize_path(&directory);
        let name = directory
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(&relative);
        let id = context.facts.add_node(
            "rust",
            "directory",
            &relative,
            name,
            &relative,
            &relative,
            None,
            None,
            Default::default(),
        );
        let parent = directory
            .parent()
            .filter(|path| !path.as_os_str().is_empty());
        let parent_id = parent
            .map(|path| stable_id("rust", "directory", &normalize_path(path)))
            .unwrap_or_else(|| repo_id.clone());
        context.facts.add_edge(&parent_id, &id, "contains", None);
    }
    for source in context.sources.values() {
        let file_id = context.facts.add_node(
            "rust",
            "file",
            &source.relative,
            Path::new(&source.relative)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or(&source.relative),
            &source.relative,
            &source.relative,
            Some(content_id(source.syntax.text().as_bytes())),
            None,
            Default::default(),
        );
        let parent = Path::new(&source.relative).parent();
        let parent_id = parent
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| stable_id("rust", "directory", &normalize_path(path)))
            .unwrap_or(repo_id.clone());
        context
            .facts
            .add_edge(&parent_id, &file_id, "contains", None);
    }
}

pub(crate) fn add_crates(context: &mut Context, metadata: &[Metadata]) -> Vec<PathBuf> {
    let mut packages = metadata_packages(metadata);
    packages.sort_by(|left, right| {
        left.name.cmp(&right.name).then_with(|| {
            left.manifest_path
                .as_str()
                .cmp(right.manifest_path.as_str())
        })
    });
    let packages: Vec<_> = packages
        .into_iter()
        .map(|package| {
            let manifest_path = package.manifest_path.as_std_path();
            let package_root = fs::canonicalize(manifest_path)
                .unwrap_or_else(|_| manifest_path.to_path_buf())
                .parent()
                .unwrap_or(Path::new("."))
                .to_path_buf();
            let targets = target_identities(&package);
            (package, package_root, targets)
        })
        .collect();
    let mut libraries = BTreeMap::new();
    for (_, package_root, targets) in &packages {
        if let Some((target_qn, target)) = targets
            .iter()
            .find(|(_, target)| is_importable_library(target))
        {
            let root = target.src_path.as_std_path();
            let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            if source_path_for(context, &root).is_some() {
                libraries.insert(
                    package_root.clone(),
                    (target.name.clone(), target_qn.clone()),
                );
            }
        }
    }
    // Loaded packages remain boundaries even when every target source is ignored.
    let mut package_roots = Vec::with_capacity(packages.len());
    for (package, package_root, targets) in packages {
        package_roots.push(package_root.clone());
        let mut local_crates = BTreeMap::<String, BTreeSet<String>>::new();
        let mut external_crates = BTreeSet::new();
        for dependency in &package.dependencies {
            let local = dependency.path.as_ref().and_then(|path| {
                let path = fs::canonicalize(path.as_std_path()).ok()?;
                libraries.get(&path)
            });
            if let Some((target_name, target_qn)) = local {
                let name = dependency.rename.as_deref().unwrap_or(target_name);
                local_crates
                    .entry(name.replace('-', "_"))
                    .or_default()
                    .insert(target_qn.clone());
            } else {
                let name = dependency.rename.as_deref().unwrap_or(&dependency.name);
                external_crates.insert(name.replace('-', "_"));
            }
        }
        for (qn, target) in targets {
            let root_path = PathBuf::from(target.src_path.as_std_path());
            let root = fs::canonicalize(&root_path).unwrap_or(root_path);
            let Some(root) = source_path_for(context, &root) else {
                continue;
            };
            let is_library = is_importable_library(&target);
            let is_binary = target.is_bin();
            let path = relative_path(&context.repo, package_root.join("Cargo.toml"));
            let mut attributes = std::collections::BTreeMap::new();
            attributes.insert("package".into(), Value::String(package.name.clone()));
            attributes.insert(
                "target_kind".into(),
                Value::String(
                    target
                        .kind
                        .first()
                        .map(|kind| kind.to_string().to_lowercase())
                        .unwrap_or_else(|| "crate".into()),
                ),
            );
            let node_id = context.facts.add_node(
                "rust",
                "module",
                &format!("crate:{qn}"),
                &target.name,
                &path,
                &qn,
                None,
                None,
                attributes,
            );
            context.modules.insert(qn.clone(), node_id.clone());
            context
                .crate_index
                .entry(qn.clone())
                .or_insert(context.crates.len());
            context
                .crates
                .push(crate::adapters::rust::model::CrateContext {
                    qn,
                    node_id,
                    root,
                    package_root: package_root.clone(),
                    is_library,
                    is_binary,
                    local_crates: local_crates.clone(),
                    external_crates: external_crates.clone(),
                });
        }
    }
    package_roots
}
#[cfg(test)]
mod tests {
    use super::{is_analyzable_target_kind, load_metadata, metadata_packages, repository_identity};
    use crate::IgnorePolicy;
    use crate::adapters::rust::RustAdapter;
    use crate::adapters::rust::contract::stable_id;
    use crate::{AdapterMode, AdapterRequest, FactRecord, LanguageAdapter};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_repo(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lexicon-rust-discovery-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn accepts_all_cargo_rust_code_target_kinds() {
        for kind in [
            "lib",
            "rlib",
            "dylib",
            "cdylib",
            "staticlib",
            "proc-macro",
            "bin",
            "example",
            "test",
            "bench",
            "custom-build",
        ] {
            assert!(is_analyzable_target_kind(kind), "rejected {kind}");
        }
        assert!(!is_analyzable_target_kind("unknown"));
    }

    #[test]
    fn lexiconignore_skips_nested_broken_manifests_and_sources() {
        let repo = temp_repo("third-party-ignore");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(repo.join("third_party/patch/src")).unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(repo.join("src/lib.rs"), "pub fn ok() -> i32 { 1 }\n").unwrap();
        // Standalone manifest with invalid workspace syntax that would fail `cargo metadata`.
        fs::write(
            repo.join("third_party/patch/Cargo.toml"),
            "[package]\nname = \"broken\"\nversion.workspace = true\n",
        )
        .unwrap();
        fs::write(
            repo.join("third_party/patch/src/lib.rs"),
            "pub fn ignored_fn() -> i32 { 2 }\n",
        )
        .unwrap();
        fs::write(repo.join(".lexiconignore"), "third_party/\n").unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let policy = IgnorePolicy::load(&canonical).unwrap();
        let (metadata, unloadable) = load_metadata(&canonical, &policy).unwrap();
        assert!(unloadable.is_empty());
        let packages = metadata_packages(&metadata);
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].name, "demo");

        let analysis = RustAdapter
            .analyze(&AdapterRequest {
                repository: repo.clone(),
                language: "rust".into(),
                mode: AdapterMode::Full,
                changed_files: Vec::new(),
                removed_files: Vec::new(),
                workers: 1,
                shards: 1,
                merge_fan_in: 2,
            })
            .unwrap();
        let file_paths: Vec<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node) if node.kind == "file" => Some(node.path.as_str()),
                _ => None,
            })
            .collect();
        assert!(file_paths.contains(&"src/lib.rs"));
        assert!(
            !file_paths
                .iter()
                .any(|path| path.starts_with("third_party"))
        );

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn lexiconignore_filters_workspace_metadata_packages_and_file_rules() {
        let repo = temp_repo("workspace-filter");
        fs::create_dir_all(repo.join("crates/app/src")).unwrap();
        fs::create_dir_all(repo.join("crates/ignored_member/src")).unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/app\", \"crates/ignored_member\"]\nresolver = \"2\"\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/app/Cargo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nignored_member = { path = \"../ignored_member\" }\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/app/src/lib.rs"),
            "pub mod keep;\npub mod skip;\npub fn run() -> i32 { keep::val() }\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/app/src/keep.rs"),
            "pub fn val() -> i32 { 7 }\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/app/src/skip.rs"),
            "pub fn skipped() -> i32 { 9 }\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/ignored_member/Cargo.toml"),
            "[package]\nname = \"ignored_member\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nignored_only_dep = \"1.0\"\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/ignored_member/src/lib.rs"),
            "pub fn secret() -> i32 { 42 }\n",
        )
        .unwrap();
        // Ignore only the member's Cargo.toml (leaving its src/lib.rs discoverable) plus
        // a file-level pattern with negation in crates/app/src/.
        fs::write(
            repo.join(".lexiconignore"),
            "crates/ignored_member/Cargo.toml\ncrates/app/src/*.rs\n!crates/app/src/lib.rs\n!crates/app/src/keep.rs\n",
        )
        .unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let policy = IgnorePolicy::load(&canonical).unwrap();
        let (metadata, unloadable) = load_metadata(&canonical, &policy).unwrap();
        assert!(unloadable.is_empty());
        let packages = metadata_packages(&metadata);
        let package_names: Vec<&str> = packages.iter().map(|pkg| pkg.name.as_str()).collect();
        assert_eq!(package_names, vec!["app"]);
        assert_eq!(repository_identity(&canonical, &metadata), "app");

        let analysis = RustAdapter
            .analyze(&AdapterRequest {
                repository: repo.clone(),
                language: "rust".into(),
                mode: AdapterMode::Full,
                changed_files: Vec::new(),
                removed_files: Vec::new(),
                workers: 1,
                shards: 1,
                merge_fan_in: 2,
            })
            .unwrap();
        let local_module_qns: Vec<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node)
                    if node.kind == "module" && !node.path.starts_with("@dependencies/") =>
                {
                    Some(node.qualified_name.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(local_module_qns.contains(&"app::app"));
        assert!(
            !local_module_qns
                .iter()
                .any(|qn| qn.contains("ignored_member"))
        );

        let external_dep_paths: Vec<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node)
                    if node.kind == "module" && node.path.starts_with("@dependencies/") =>
                {
                    Some(node.path.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(external_dep_paths.contains(&"@dependencies/rust/ignored_member"));
        assert!(!external_dep_paths.contains(&"@dependencies/rust/ignored_only_dep"));

        let file_paths: Vec<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node) if node.kind == "file" => Some(node.path.as_str()),
                _ => None,
            })
            .collect();
        assert!(file_paths.contains(&"crates/app/src/lib.rs"));
        assert!(file_paths.contains(&"crates/app/src/keep.rs"));
        assert!(!file_paths.contains(&"crates/app/src/skip.rs"));

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn ignored_manifests_and_sources_do_not_shadow_retained_paths() {
        let repo = temp_repo("case-distinct");
        fs::create_dir_all(repo.join("crates/foo/src")).unwrap();
        // Exercise case-only siblings when the adapter and the volume can distinguish them.
        let (ignored, shadow) = if cfg!(windows) || repo.join("crates/Foo").try_exists().unwrap() {
            ("ignored", "ignored.rs")
        } else {
            ("Foo", "Lib.rs")
        };
        let ignored_crate = repo.join("crates").join(ignored);
        let ignored_source = format!("crates/foo/src/{shadow}");
        fs::create_dir_all(ignored_crate.join("src")).unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
        )
        .unwrap();
        fs::write(
            ignored_crate.join("Cargo.toml"),
            "[package]\nname = \"upper_pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\npath = \"src/Lib.rs\"\n",
        )
        .unwrap();
        fs::write(
            ignored_crate.join("src/Lib.rs"),
            "pub fn upper() -> i32 { 1 }\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/foo/Cargo.toml"),
            "[package]\nname = \"lower_pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/foo/src/lib.rs"),
            "pub fn lower() -> i32 { 2 }\n",
        )
        .unwrap();
        fs::write(
            repo.join(&ignored_source),
            "pub fn shadowed() -> i32 { 3 }\n",
        )
        .unwrap();
        fs::write(
            repo.join(".lexiconignore"),
            format!("crates/{ignored}/Cargo.toml\n{ignored_source}\n"),
        )
        .unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let policy = IgnorePolicy::load(&canonical).unwrap();
        let (metadata, unloadable) = load_metadata(&canonical, &policy).unwrap();
        assert!(unloadable.is_empty());
        let packages = metadata_packages(&metadata);
        let package_names: Vec<&str> = packages.iter().map(|pkg| pkg.name.as_str()).collect();
        assert_eq!(package_names, vec!["lower_pkg"]);
        assert_eq!(repository_identity(&canonical, &metadata), "lower_pkg");

        let analysis = RustAdapter
            .analyze(&AdapterRequest {
                repository: repo.clone(),
                language: "rust".into(),
                mode: AdapterMode::Full,
                changed_files: Vec::new(),
                removed_files: Vec::new(),
                workers: 1,
                shards: 1,
                merge_fan_in: 2,
            })
            .unwrap();
        let local_module_qns: Vec<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node)
                    if node.kind == "module" && !node.path.starts_with("@dependencies/") =>
                {
                    Some(node.qualified_name.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(local_module_qns.contains(&"lower_pkg::lower_pkg"));
        assert!(!local_module_qns.iter().any(|qn| qn.contains("upper_pkg")));

        let file_paths: Vec<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node) if node.kind == "file" => Some(node.path.as_str()),
                _ => None,
            })
            .collect();
        assert!(file_paths.contains(&"crates/foo/src/lib.rs"));
        assert!(!file_paths.contains(&ignored_source.as_str()));

        let _ = fs::remove_dir_all(&repo);
    }

    #[cfg(unix)]
    #[test]
    fn diagnostic_keys_preserve_non_utf8_manifest_identity() {
        use std::os::unix::ffi::OsStrExt;
        let key = |path: &[u8]| {
            super::manifest_key(std::path::Path::new(std::ffi::OsStr::from_bytes(path)))
        };
        assert_ne!(key(b"bad\xfe/Cargo.toml"), key(b"bad\xff/Cargo.toml"));
        assert_ne!(key(b"bad\xfe/Cargo.toml"), key(b"bad\\xfe/Cargo.toml"));
    }

    #[test]
    fn unloadable_nested_manifest_degrades_instead_of_failing_the_scan() {
        let repo = temp_repo("unloadable-nested");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(repo.join("tests/fixtures/sample/src")).unwrap();
        fs::create_dir_all(repo.join("tests/fixtures/sample/nested_bad/src")).unwrap();
        fs::create_dir_all(repo.join("tests/fixtures/sample/standalone/src")).unwrap();
        fs::create_dir_all(repo.join("tests/fixtures/sample_extra/src")).unwrap();
        fs::create_dir_all(repo.join("tests/fixtures/good/src")).unwrap();
        // The root workspace does not list the fixture, so Cargo rejects the
        // fixture manifest as belonging to a workspace it is not a member of.
        fs::write(
            repo.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            repo.join("src/lib.rs"),
            "#[path = \"../tests/fixtures/sample/src/included.rs\"]\npub mod included;\n\npub fn shared() {\n    real();\n    included::from_explicit_path();\n}\npub fn real() {}\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/Cargo.toml"),
            "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/src/lib.rs"),
            "pub fn shared() {\n    fixture_only();\n}\npub fn fixture_only() {}\npub fn swallowed(r: Result<(), ()>) {\n    if let Err(_) = r {}\n}\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/nested_bad/Cargo.toml"),
            "[package]\nname = \"nested_bad\"\nversion.workspace = true\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/nested_bad/src/lib.rs"),
            "pub fn nested_bad_fn() {}\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample_extra/src/lib.rs"),
            "pub fn sibling_prefix_fn() {}\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/src/included.rs"),
            "pub fn from_explicit_path() {}\n",
        )
        .unwrap();
        // An independently loaded child nested under the unloadable project
        // keeps both its crate root and its own fallback files.
        fs::write(
            repo.join("tests/fixtures/sample/standalone/Cargo.toml"),
            "[package]\nname = \"standalone\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/standalone/src/lib.rs"),
            "pub fn child_entry() {\n    child_helper();\n}\npub fn child_helper() {}\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/standalone/src/orphan.rs"),
            "pub fn child_orphan() {}\n",
        )
        .unwrap();
        // A standalone sibling in the same depth batch still loads.
        fs::write(
            repo.join("tests/fixtures/good/Cargo.toml"),
            "[package]\nname = \"good\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/good/src/lib.rs"),
            "pub fn good() {}\n",
        )
        .unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let policy = IgnorePolicy::load(&canonical).unwrap();
        let (metadata, unloadable) = load_metadata(&canonical, &policy).unwrap();
        let mut package_names: Vec<String> = metadata_packages(&metadata)
            .into_iter()
            .map(|package| package.name)
            .collect();
        package_names.sort();
        assert_eq!(package_names, vec!["demo", "good", "standalone"]);
        let fixture = ["tests", "fixtures", "sample", "Cargo.toml"]
            .iter()
            .fold(canonical.clone(), |path, part| path.join(part));
        let nested_bad = ["tests", "fixtures", "sample", "nested_bad", "Cargo.toml"]
            .iter()
            .fold(canonical.clone(), |path, part| path.join(part));
        assert_eq!(unloadable, vec![fixture, nested_bad]);

        let mut analysis = RustAdapter
            .analyze(&AdapterRequest {
                repository: canonical.clone(),
                language: "rust".into(),
                mode: AdapterMode::Full,
                changed_files: Vec::new(),
                removed_files: Vec::new(),
                workers: 1,
                shards: 1,
                merge_fan_in: 2,
            })
            .unwrap();
        analysis.canonicalize().unwrap();
        analysis.validate().unwrap();
        let file_paths: Vec<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node) if node.kind == "file" => Some(node.path.as_str()),
                _ => None,
            })
            .collect();
        assert!(file_paths.contains(&"src/lib.rs"));
        assert!(file_paths.contains(&"tests/fixtures/sample/src/lib.rs"));
        assert!(file_paths.contains(&"tests/fixtures/sample/src/included.rs"));
        assert!(file_paths.contains(&"tests/fixtures/sample/standalone/src/lib.rs"));
        assert!(file_paths.contains(&"tests/fixtures/sample/standalone/src/orphan.rs"));

        let nodes_by_qn: BTreeMap<&str, &str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node) => Some((node.qualified_name.as_str(), node.id.as_str())),
                _ => None,
            })
            .collect();
        assert!(!nodes_by_qn.contains_key("demo::demo::fixture_only"));
        assert!(!nodes_by_qn.contains_key("demo::demo::nested_bad_fn"));
        assert!(nodes_by_qn.contains_key("demo::demo::sibling_prefix_fn"));
        assert!(nodes_by_qn.contains_key("demo::demo::included::from_explicit_path"));
        assert!(nodes_by_qn.contains_key("standalone::standalone::child_orphan"));
        assert!(nodes_by_qn.contains_key("good::good::good"));
        // Excluded unloadable files must not emit semantic capability or error-handler protocol nodes.
        assert!(!analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Node(node)
                if node.kind == "protocol"
                    && matches!(
                        node.path.as_str(),
                        "tests/fixtures/sample/src/lib.rs"
                            | "tests/fixtures/sample/nested_bad/src/lib.rs"
                    )
        )));

        let shared_id = nodes_by_qn["demo::demo::shared"];
        let real_id = nodes_by_qn["demo::demo::real"];
        let explicit_id = nodes_by_qn["demo::demo::included::from_explicit_path"];
        let shared_calls: BTreeSet<&str> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Edge(edge) if edge.source == shared_id && edge.relation == "calls" => {
                    Some(edge.target.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(shared_calls, BTreeSet::from([real_id, explicit_id]));

        let child_entry_id = nodes_by_qn["standalone::standalone::child_entry"];
        let child_helper_id = nodes_by_qn["standalone::standalone::child_helper"];
        assert!(analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Edge(edge)
                if edge.source == child_entry_id
                    && edge.target == child_helper_id
                    && edge.relation == "calls"
        )));

        let degraded: Vec<(&str, &str, &str)> = analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Unresolved(item) if item.reason == "compiler-analysis-failed" => {
                    Some((
                        item.relation.as_str(),
                        item.expression.as_str(),
                        item.source.as_str(),
                    ))
                }
                _ => None,
            })
            .collect();
        // Multiple packages loaded, so the repository is named after its directory.
        let name = canonical.file_name().unwrap().to_str().unwrap();
        let repository = stable_id("rust", "repository", name);
        assert_eq!(
            degraded,
            vec![
                (
                    "contains",
                    "tests/fixtures/sample/Cargo.toml",
                    repository.as_str()
                ),
                (
                    "contains",
                    "tests/fixtures/sample/nested_bad/Cargo.toml",
                    repository.as_str()
                ),
            ]
        );
        assert!(!analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(item)
                if item.reason == "unsupported-form"
                    && item.expression == "tests/fixtures/sample/src/lib.rs"
        )));

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn loaded_root_with_only_ignored_members_still_degrades_nested_failures() {
        let repo = temp_repo("unloadable-ignored-members");
        fs::create_dir_all(repo.join("crates/only/src")).unwrap();
        fs::create_dir_all(repo.join("tests/fixtures/sample/src")).unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/only\"]\nresolver = \"2\"\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/only/Cargo.toml"),
            "[package]\nname = \"only\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(repo.join("crates/only/src/lib.rs"), "pub fn only() {}\n").unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/Cargo.toml"),
            "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            repo.join("tests/fixtures/sample/src/lib.rs"),
            "pub fn fixture() {}\n",
        )
        .unwrap();
        fs::write(repo.join(".lexiconignore"), "crates/only/Cargo.toml\n").unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let policy = IgnorePolicy::load(&canonical).unwrap();
        let (metadata, unloadable) = load_metadata(&canonical, &policy).unwrap();
        assert!(metadata.is_empty());
        assert_eq!(unloadable.len(), 1);
        assert!(unloadable[0].ends_with("tests/fixtures/sample/Cargo.toml"));

        let mut analysis = RustAdapter
            .analyze(&AdapterRequest {
                repository: canonical,
                language: "rust".into(),
                mode: AdapterMode::Full,
                changed_files: Vec::new(),
                removed_files: Vec::new(),
                workers: 1,
                shards: 1,
                merge_fan_in: 2,
            })
            .unwrap();
        analysis.canonicalize().unwrap();
        analysis.validate().unwrap();
        assert!(analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Node(node)
                if node.kind == "file" && node.path == "tests/fixtures/sample/src/lib.rs"
        )));
        assert!(analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(item)
                if item.reason == "compiler-analysis-failed"
                    && item.expression == "tests/fixtures/sample/Cargo.toml"
        )));
        assert!(!analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(item)
                if item.reason == "unsupported-form"
                    && item.expression == "tests/fixtures/sample/src/lib.rs"
        )));

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn fallback_preserves_referenced_modules_and_healthy_ancestor_ownership() {
        let repo = temp_repo("fallback-references");
        fs::create_dir_all(repo.join("src/bad/src")).unwrap();
        fs::create_dir_all(repo.join("child/src")).unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(repo.join("src/lib.rs"), "").unwrap();
        fs::write(repo.join("src/bad/Cargo.toml"), "broken = [").unwrap();
        fs::write(
            repo.join("child/Cargo.toml"),
            "[package]\nname = \"child\"\nversion = \"0.1.0\"\n[workspace]\n",
        )
        .unwrap();
        fs::write(repo.join("child/src/lib.rs"), "").unwrap();
        fs::write(repo.join(".lexiconignore"), "child/src/lib.rs\n").unwrap();
        fs::write(repo.join("child/extra.rs"), "pub fn extra() {}").unwrap();
        for name in ["aaa", "zzz"] {
            fs::write(
                repo.join(format!("src/{name}.rs")),
                format!("#[path = \"bad/src/{name}.rs\"] pub mod {name};"),
            )
            .unwrap();
            fs::write(
                repo.join(format!("src/bad/src/{name}.rs")),
                "pub fn explicit() {}",
            )
            .unwrap();
        }
        let mut analysis = RustAdapter
            .analyze(&AdapterRequest {
                repository: repo.canonicalize().unwrap(),
                language: "rust".into(),
                mode: AdapterMode::Full,
                changed_files: Vec::new(),
                removed_files: Vec::new(),
                workers: 1,
                shards: 1,
                merge_fan_in: 2,
            })
            .unwrap();
        analysis.canonicalize().unwrap();
        analysis.validate().unwrap();
        for qn in [
            "demo::demo::extra",
            "demo::demo::aaa::explicit",
            "demo::demo::zzz::explicit",
            "@semantic/capabilities/rust/src/bad/src/aaa.rs",
            "@semantic/capabilities/rust/src/bad/src/zzz.rs",
        ] {
            assert!(
                analysis
                    .records
                    .iter()
                    .any(|r| matches!(r, FactRecord::Node(n) if n.qualified_name == qn)),
                "missing {qn}"
            );
        }
        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn fallback_identity_is_stable_when_unrelated_test_targets_change() {
        let repo = temp_repo("fallback-identity");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(repo.join("src/lib.rs"), "pub fn library() {}").unwrap();
        fs::write(repo.join("src/orphan.rs"), "pub fn orphan() {}").unwrap();

        let identities = || {
            let analysis = RustAdapter
                .analyze(&AdapterRequest {
                    repository: repo.canonicalize().unwrap(),
                    language: "rust".into(),
                    mode: AdapterMode::Full,
                    changed_files: Vec::new(),
                    removed_files: Vec::new(),
                    workers: 1,
                    shards: 1,
                    merge_fan_in: 2,
                })
                .unwrap();
            analysis
                .records
                .iter()
                .find_map(|record| match record {
                    FactRecord::Node(node) if node.name == "orphan" => {
                        Some((node.id.clone(), node.qualified_name.clone()))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let before = identities();
        assert_eq!(before.1, "demo::demo::orphan");
        fs::create_dir_all(repo.join("tests")).unwrap();
        fs::write(repo.join("tests/zzz.rs"), "#[test] fn extra() {}").unwrap();
        assert_eq!(before, identities());
        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn root_manifest_failure_stays_fatal() {
        let repo = temp_repo("unloadable-root");
        fs::create_dir_all(repo.join("crates/ok/src")).unwrap();
        fs::write(
            repo.join("Cargo.toml"),
            "[package]\nname = \"broken\"\nversion.workspace = true\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/ok/Cargo.toml"),
            "[package]\nname = \"ok\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/ok/src/lib.rs"),
            "pub fn ok() -> i32 { 1 }\n",
        )
        .unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let policy = IgnorePolicy::load(&canonical).unwrap();
        let error = load_metadata(&canonical, &policy).unwrap_err();
        assert!(error.to_string().starts_with("cargo metadata failed for "));

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn mixed_nested_manifests_without_root_degrade_broken_sibling() {
        let repo = temp_repo("unloadable-no-root");
        fs::write(repo.join("example.rs"), "fn example() {}").unwrap();
        let child = repo.join("crates/broken/child");
        fs::create_dir_all(child.join("src")).unwrap();
        fs::write(
            child.join("Cargo.toml"),
            "[package]\nname = \"child\"\nversion = \"0.1.0\"\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(child.join("src/lib.rs"), "pub fn entry() {}").unwrap();
        fs::write(child.join("extra.rs"), "fn extra() {}").unwrap();
        fs::write(
            repo.join(".lexiconignore"),
            "crates/broken/child/src/lib.rs\n",
        )
        .unwrap();
        fs::create_dir_all(repo.join("crates/ok/src")).unwrap();
        fs::create_dir_all(repo.join("crates/broken/src")).unwrap();
        fs::write(
            repo.join("crates/ok/Cargo.toml"),
            "[package]\nname = \"ok\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/ok/src/lib.rs"),
            "pub fn ok() -> i32 { 1 }\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/broken/Cargo.toml"),
            "[package]\nname = \"broken\"\nversion.workspace = true\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/broken/src/lib.rs"),
            "pub fn broken() {}\n",
        )
        .unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let mut analysis = RustAdapter
            .analyze(&AdapterRequest {
                repository: canonical,
                language: "rust".into(),
                mode: AdapterMode::Full,
                changed_files: Vec::new(),
                removed_files: Vec::new(),
                workers: 1,
                shards: 1,
                merge_fan_in: 2,
            })
            .unwrap();
        analysis.canonicalize().unwrap();
        analysis.validate().unwrap();
        assert!(analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Node(node) if node.qualified_name == "ok::ok::ok"
        )));
        for path in ["example.rs", "crates/broken/child/extra.rs"] {
            assert!(
                analysis.records.iter().any(|record| matches!(
                    record, FactRecord::Unresolved(item)
                        if item.reason == "unsupported-form" && item.expression == path
                )),
                "missing standalone diagnostic for {path}"
            );
            assert!(
                analysis.records.iter().any(|record| matches!(
                    record, FactRecord::Node(node)
                        if node.qualified_name == format!("@semantic/capabilities/rust/{path}")
                )),
                "missing capabilities for {path}"
            );
        }
        assert!(analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(item)
                if item.reason == "compiler-analysis-failed"
                    && item.expression == "crates/broken/Cargo.toml"
        )));
        assert!(!analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Node(node) if node.qualified_name.ends_with("::broken")
        )));

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn scan_fails_when_no_manifest_loads() {
        let repo = temp_repo("unloadable-only");
        fs::create_dir_all(repo.join("crates/broken/src")).unwrap();
        fs::write(
            repo.join("crates/broken/Cargo.toml"),
            "[package]\nname = \"broken\"\nversion.workspace = true\n",
        )
        .unwrap();
        fs::write(
            repo.join("crates/broken/src/lib.rs"),
            "pub fn ok() -> i32 { 1 }\n",
        )
        .unwrap();

        let canonical = fs::canonicalize(&repo).unwrap();
        let policy = IgnorePolicy::load(&canonical).unwrap();
        let error = load_metadata(&canonical, &policy).unwrap_err();
        assert!(error.to_string().starts_with("cargo metadata failed for "));

        let _ = fs::remove_dir_all(&repo);
    }
}
