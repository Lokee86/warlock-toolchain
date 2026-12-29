use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use crate::repository::go_module_cache_entry;
use crate::{IgnorePolicy, ScanExecutionError};

use super::model::{SourceFile, normalize_source_path};

const MAX_SOURCE_LOAD_WORKERS: usize = 16;

struct SourceDescriptor {
    path: PathBuf,
    relative: String,
    extension: String,
}

pub(crate) fn collect_source_files(
    root: &Path,
    allowed_languages: &HashSet<String>,
) -> Result<Vec<SourceFile>, ScanExecutionError> {
    let mut descriptors = Vec::new();
    walk(
        root,
        root,
        &IgnorePolicy::load(root)?,
        allowed_languages,
        &mut descriptors,
    )?;
    descriptors.sort_by(|left, right| left.relative.cmp(&right.relative));
    load_sources(&descriptors)
}

/// The checkout can contain eligible sources omitted by the language adapters
/// (for example, a newly created file matched by .lexiconignore).
pub(crate) fn has_untracked_sources(
    root: &Path,
    allowed_languages: &HashSet<String>,
    tracked: &HashSet<String>,
) -> Result<bool, ScanExecutionError> {
    let mut descriptors = Vec::new();
    walk(
        root,
        root,
        &IgnorePolicy::load(root)?,
        allowed_languages,
        &mut descriptors,
    )?;
    Ok(descriptors
        .iter()
        .any(|file| !tracked.contains(&file.relative)))
}

pub(crate) fn load_single_source(
    root: &Path,
    policy: &IgnorePolicy,
    relative_path: &str,
    expected_content_id: &str,
    allowed_languages: &HashSet<String>,
) -> Result<Option<SourceFile>, ScanExecutionError> {
    let relative = normalize_source_path(relative_path);
    let path = root.join(&relative);
    if ignored_source_path(&relative, &path, policy) {
        return Ok(None);
    }
    if relative.split('/').rev().skip(1).any(ignored_directory)
        || Path::new(&relative)
            .ancestors()
            .skip(1)
            .any(go_module_cache_entry)
    {
        return Ok(None);
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| format!(".{}", value.to_ascii_lowercase()))
        .unwrap_or_default();
    let Some(language) = source_language(&extension) else {
        return Ok(None);
    };
    if !allowed_languages.contains(language) {
        return Ok(None);
    }
    let metadata = fs::metadata(&path)?;
    if !metadata.is_file() || metadata.len() > 2 * 1024 * 1024 {
        return Ok(None);
    }
    load_source(
        &SourceDescriptor {
            path,
            relative,
            extension,
        },
        Some(expected_content_id),
    )
}

fn walk(
    root: &Path,
    directory: &Path,
    policy: &IgnorePolicy,
    allowed: &HashSet<String>,
    result: &mut Vec<SourceDescriptor>,
) -> Result<(), ScanExecutionError> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(ignored_directory)
                || path.strip_prefix(root).is_ok_and(go_module_cache_entry)
            {
                continue;
            }
            walk(root, &path, policy, allowed, result)?;
            continue;
        }

        let relative = path
            .strip_prefix(root)
            .map_err(|error| ScanExecutionError::new(error.to_string()))?
            .to_string_lossy();
        let relative = normalize_source_path(&relative);
        if ignored_source_path(&relative, &path, policy) {
            continue;
        }
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| format!(".{}", value.to_ascii_lowercase()))
            .unwrap_or_default();
        let Some(language) = source_language(&extension) else {
            continue;
        };
        if !allowed.contains(language) || entry.metadata()?.len() > 2 * 1024 * 1024 {
            continue;
        }
        result.push(SourceDescriptor {
            path,
            relative,
            extension,
        });
    }
    Ok(())
}

fn load_sources(descriptors: &[SourceDescriptor]) -> Result<Vec<SourceFile>, ScanExecutionError> {
    if descriptors.is_empty() {
        return Ok(Vec::new());
    }
    let workers = descriptors
        .len()
        .min(
            thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1),
        )
        .clamp(1, MAX_SOURCE_LOAD_WORKERS);
    let chunk_size = descriptors.len().div_ceil(workers);

    thread::scope(|scope| {
        let handles = descriptors
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|descriptor| load_source(descriptor, None))
                        .collect::<Result<Vec<_>, ScanExecutionError>>()
                })
            })
            .collect::<Vec<_>>();

        let mut result = Vec::with_capacity(descriptors.len());
        for handle in handles {
            let loaded = handle
                .join()
                .map_err(|_| ScanExecutionError::new("Interstack source loader panicked"))??;
            result.extend(loaded.into_iter().flatten());
        }
        Ok(result)
    })
}

fn load_source(
    descriptor: &SourceDescriptor,
    expected_content_id: Option<&str>,
) -> Result<Option<SourceFile>, ScanExecutionError> {
    let data = fs::read(&descriptor.path)?;
    if expected_content_id.is_some_and(|expected| expected != crate::content_id(&data)) {
        return Err(ScanExecutionError::new(format!(
            "interstack source changed during scan: {}",
            descriptor.relative
        )));
    }
    if data.contains(&0) {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&data).replace("\r\n", "\n");
    Ok(Some(SourceFile {
        path: descriptor.relative.clone(),
        extension: descriptor.extension.clone(),
        lines: text.split('\n').map(str::to_owned).collect(),
    }))
}

fn ignored_directory(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".devenv"
            | ".direnv"
            | ".gocache"
            | ".gopath"
            | ".lexicon"
            | ".arcana"
            | ".grimoire"
            | ".warlock"
            | ".worktrees"
            | ".workingtrees"
            | ".ddocs"
            | ".blood"
            | ".obsidian"
            | "node_modules"
            | "vendor"
            | "target"
            | "build"
            | "dist"
            | "coverage"
            | ".bundle"
    )
}

fn ignored_source_path(relative: &str, path: &Path, policy: &IgnorePolicy) -> bool {
    // Go route detection reads raw text, so it must honor the Go inventory exclusions.
    (relative.ends_with(".go") && policy.ignored(path, false))
        || relative.split('/').any(|part| {
            matches!(
                part.to_ascii_lowercase().as_str(),
                "test" | "tests" | "spec" | "fixtures"
            )
        })
}

fn source_language(extension: &str) -> Option<&'static str> {
    match extension {
        ".blood" => Some("blood"),
        ".go" => Some("go"),
        ".rb" => Some("ruby"),
        ".gd" => Some("gdscript"),
        ".ts" | ".tsx" | ".js" | ".jsx" => Some("typescript"),
        ".py" => Some("python"),
        ".rs" => Some("rust"),
        _ => None,
    }
}

#[test]
fn full_and_incremental_walks_agree_on_go_cache_and_fixture_boundaries() {
    let root = std::env::temp_dir().join(format!("interstack-go-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let allowed = HashSet::from(["go".to_string(), "python".to_string()]);
    fs::write(root.join(".lexiconignore"), "/local-cache/\n/hidden.go\n").unwrap();
    let policy = IgnorePolicy::load(&root).unwrap();
    let content = b"package example\n";
    for relative in [
        ".devenv/state/app.go",
        "local-cache/routes.go",
        "hidden.go",
        "pkg/mod/example.org/tools@v1.2.3/main.go",
        "testdata/nested/bad.go",
    ] {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        assert!(
            load_single_source(
                &root,
                &policy,
                relative,
                &crate::content_id(content),
                &allowed
            )
            .unwrap()
            .is_none()
        );
    }
    fs::write(root.join("testdata/keep.py"), "x = 1\n").unwrap();
    let sources = collect_source_files(&root, &allowed).unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].path, "testdata/keep.py");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn changed_source_cannot_be_cached_under_a_previous_digest() {
    let dir = std::env::temp_dir().join(format!("interstack-digest-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("example.py");
    fs::write(&file, b"answer = 42").unwrap();
    let allowed = HashSet::from(["python".to_string()]);
    let policy = IgnorePolicy::load(&dir).unwrap();
    let read = |bytes| {
        load_single_source(
            &dir,
            &policy,
            "example.py",
            &crate::content_id(bytes),
            &allowed,
        )
    };
    assert!(read(b"answer = 42").unwrap().is_some());
    assert!(read(b"answer = 1").is_err());
    fs::remove_file(file).unwrap();
    assert!(read(b"answer = 42").is_err());
    fs::remove_dir(dir).unwrap();
}
