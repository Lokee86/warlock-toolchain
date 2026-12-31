use std::path::{Path, PathBuf};

use crate::IgnorePolicy;
use anyhow::Result;
use std::fs;

/// Repo-relative slash-separated path, matching the Rust adapter's published
/// path convention on every platform.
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
    use std::path::Component;

    let mut prefix = String::new();
    let mut rooted = false;
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(value) => {
                prefix = value.as_os_str().to_string_lossy().replace('\\', "/");
            }
            Component::RootDir => rooted = true,
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.last().is_some_and(|part| part != "..") {
                    parts.pop();
                } else if !rooted {
                    parts.push("..".into());
                }
            }
            Component::Normal(value) => parts.push(value.to_string_lossy().into_owned()),
        }
    }
    let joined = parts.join("/");
    if rooted || !prefix.is_empty() {
        let mut normalized = prefix;
        if rooted {
            normalized.push('/');
        }
        normalized.push_str(&joined);
        normalized
    } else if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

fn comparable_path(path: &Path) -> String {
    let value = path
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    #[cfg(windows)]
    {
        let value = if let Some(unc) = value
            .strip_prefix("//?/UNC/")
            .or_else(|| value.strip_prefix("//?/unc/"))
        {
            format!("//{unc}")
        } else {
            value.strip_prefix("//?/").unwrap_or(&value).to_owned()
        };
        value.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        value
    }
}

/// Deterministically discovers every file the adapter owns: `.blood` sources,
/// `package.blood` / `workspace.blood` manifests, and `package.lock` files.
/// `.blood/` (the compiler store) is skipped via the repository ignore policy.
pub(crate) fn collect_files(root: &Path, policy: &IgnorePolicy) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    collect_into(root, policy, &mut paths)?;
    paths.sort();
    Ok(paths)
}

fn collect_into(directory: &Path, policy: &IgnorePolicy, output: &mut Vec<PathBuf>) -> Result<()> {
    let entries: Vec<_> = fs::read_dir(directory)?.collect::<std::io::Result<Vec<_>>>()?;
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if file_type.is_dir() {
            if !policy.ignored_direct_child(&path, name_str.as_ref(), true) {
                collect_into(&path, policy, output)?;
            }
        } else if file_type.is_file()
            && is_blood_file(name_str.as_ref())
            && !policy.ignored_direct_child(&path, name_str.as_ref(), false)
        {
            output.push(path);
        }
    }
    Ok(())
}

pub(crate) fn is_blood_file(name: &str) -> bool {
    name.ends_with(".blood") || name == "package.lock"
}

#[cfg(test)]
mod tests {
    use super::normalize_path;
    use std::path::Path;

    #[test]
    fn normalize_path_removes_leading_dot_and_resolves_parent_segments() {
        assert_eq!(normalize_path(Path::new(".")), ".");
        assert_eq!(normalize_path(Path::new("./pkg/widget")), "pkg/widget");
        assert_eq!(normalize_path(Path::new("././pkg//widget/")), "pkg/widget");
        assert_eq!(
            normalize_path(Path::new("demo/pkg/widget")),
            "demo/pkg/widget"
        );
        assert_eq!(normalize_path(Path::new("demo/../shared")), "shared");
        assert_eq!(normalize_path(Path::new("../shared")), "../shared");
        assert_eq!(normalize_path(Path::new("/demo/./pkg")), "/demo/pkg");
    }
}
