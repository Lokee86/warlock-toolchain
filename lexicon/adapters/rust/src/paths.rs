use crate::model::{Context, SourceFile};
use proc_macro2::Span;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) fn span_value(span: Span, path: &str) -> Option<Value> {
    let start = span.start();
    let end = span.end();
    let mut value = Map::new();
    value.insert("end_column".into(), Value::Number((end.column + 1).into()));
    value.insert("end_line".into(), Value::Number(end.line.into()));
    value.insert("path".into(), Value::String(path.into()));
    value.insert(
        "start_column".into(),
        Value::Number((start.column + 1).into()),
    );
    value.insert("start_line".into(), Value::Number(start.line.into()));
    Some(Value::Object(value))
}

pub(crate) fn span_start(span: Span) -> (usize, usize) {
    let start = span.start();
    (start.line, start.column + 1)
}

pub(crate) fn relative_path(repo: &Path, path: impl AsRef<Path>) -> String {
    let path = path.as_ref();
    if let Ok(relative) = path.strip_prefix(repo) {
        return normalize_path(relative);
    }
    let repo_key = comparable_path(repo).trim_end_matches('/').to_string();
    let path_key = comparable_path(path);
    path_key
        .strip_prefix(&(repo_key + "/"))
        .map(str::to_string)
        .unwrap_or_else(|| normalize_path(path))
}

pub(crate) fn normalize_path(path: &Path) -> String {
    let value = path.to_string_lossy().replace('\\', "/");
    if value.is_empty() {
        ".".into()
    } else {
        value
    }
}

pub(crate) fn comparable_path(path: &Path) -> String {
    let value = filesystem_path(path);
    #[cfg(windows)]
    let value = value.to_ascii_lowercase();
    value
}

pub(crate) fn filesystem_path(path: &Path) -> String {
    let value = path
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    #[cfg(windows)]
    {
        if let Some(unc) = value
            .strip_prefix("//?/UNC/")
            .or_else(|| value.strip_prefix("//?/unc/"))
        {
            return format!("//{unc}");
        }
        value.strip_prefix("//?/").unwrap_or(&value).to_owned()
    }
    #[cfg(not(windows))]
    {
        value
    }
}

pub(crate) fn source_path_for(context: &Context, candidate: &Path) -> Option<PathBuf> {
    source_path(&context.sources, candidate)
}

fn source_path(sources: &BTreeMap<PathBuf, SourceFile>, candidate: &Path) -> Option<PathBuf> {
    if sources.contains_key(candidate) {
        return Some(candidate.to_path_buf());
    }
    let candidate = comparable_path(candidate);
    sources
        .keys()
        .find(|path| comparable_path(path) == candidate)
        .cloned()
}

pub(crate) fn resolve_module_file(
    sources: &BTreeMap<PathBuf, SourceFile>,
    source: &Path,
    name: &str,
) -> Option<PathBuf> {
    let parent = source.parent()?;
    let stem = source.file_stem()?.to_str()?;
    let mut bases = vec![parent.to_path_buf()];
    if stem != "lib" && stem != "main" && stem != "mod" {
        bases.push(parent.join(stem));
    }
    for base in bases {
        for candidate in [
            base.join(format!("{name}.rs")),
            base.join(name).join("mod.rs"),
        ] {
            if sources.contains_key(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

pub(crate) fn is_excluded(root: &Path, path: &Path) -> bool {
    let defaults = [
        ".git",
        ".worktrees",
        ".workingtrees",
        ".ddocs",
        ".lexicon",
        ".arcana",
        ".grimoire",
        ".pitlord",
        ".cantrip",
        ".homunculus",
        ".incubus",
        ".ritual",
        ".warlock",
        "target",
        "node_modules",
        "vendor",
        "build",
        "dist",
        "out",
    ];
    path.strip_prefix(root)
        .ok()
        .into_iter()
        .flat_map(Path::components)
        .any(|component| {
            let value = component.as_os_str().to_string_lossy();
            defaults.iter().any(|default| *default == value)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(path: &str) -> (PathBuf, SourceFile) {
        let path = PathBuf::from(path);
        (
            path.clone(),
            SourceFile {
                path,
                relative: String::new(),
                content: Vec::new(),
                syntax: syn::parse_file("").unwrap(),
            },
        )
    }

    #[test]
    fn exact_source_wins_over_a_case_folded_match() {
        let sources = BTreeMap::from([source("src/Lib.rs"), source("src/lib.rs")]);
        assert_eq!(
            source_path(&sources, Path::new("src/lib.rs")),
            Some(PathBuf::from("src/lib.rs"))
        );
        assert_eq!(
            source_path(&sources, Path::new("src/Lib.rs")),
            Some(PathBuf::from("src/Lib.rs"))
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_source_matching_preserves_case_and_backslashes() {
        let sources = BTreeMap::from([source("src/Lib.rs"), source(r"src\literal.rs")]);
        assert!(source_path(&sources, Path::new("src/lib.rs")).is_none());
        assert!(source_path(&sources, Path::new("src/literal.rs")).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_comparison_handles_extended_unc_and_drive_paths() {
        assert_eq!(
            comparable_path(Path::new(r"\\?\UNC\Server\Share\Repo")),
            comparable_path(Path::new(r"\\server\share\repo"))
        );
        assert_eq!(
            comparable_path(Path::new(r"\\?\C:\Repo\Src")),
            comparable_path(Path::new(r"C:\repo\src"))
        );
    }

    #[test]
    fn excludes_complete_warlock_state_directory_set_and_preserves_vendor() {
        let root = Path::new("/repository");
        for directory in [
            ".ddocs",
            ".lexicon",
            ".arcana",
            ".grimoire",
            ".pitlord",
            ".cantrip",
            ".homunculus",
            ".incubus",
            ".ritual",
            ".warlock",
        ] {
            assert!(
                is_excluded(root, &root.join(directory).join("ignored.rs")),
                "{directory}"
            );
        }
        assert!(is_excluded(root, &root.join("vendor").join("ignored.rs")));
        assert!(!is_excluded(root, &root.join("src").join("lib.rs")));
    }
}
