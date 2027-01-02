use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::path::{Path, PathBuf};

use std::io;

pub const IGNORE_FILE_NAME: &str = ".lexiconignore";

const IGNORED_DIRECTORIES: &[&str] = &[
    ".ddocs",
    ".demon-docs",
    ".blood",
    ".archivist",
    ".lexicon",
    ".arcana",
    ".grimoire",
    ".pitlord",
    ".cantrip",
    ".homunculus",
    ".incubus",
    ".ritual",
    ".warlock",
    ".git",
    ".hg",
    ".svn",
    ".worktrees",
    ".workingtrees",
    ".obsidian",
    ".vscode",
    ".idea",
    ".vs",
    ".zed",
    ".fleet",
    ".agents",
    ".agent",
    ".claude",
    ".cursor",
    ".codex",
    ".gemini",
    ".windsurf",
    ".aider",
    ".cline",
    ".roo",
    ".hermes",
    ".mercury",
    ".copilot",
    ".kilocode",
    ".continue",
    ".opencode",
    ".astro",
    "node_modules",
    "vendor",
    "target",
    "dist",
    "build",
    ".devenv",
    ".direnv",
    ".gocache",
    ".gopath",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
];

#[derive(Debug)]
pub struct IgnorePolicy {
    root: PathBuf,
    matcher: Option<Gitignore>,
}

impl IgnorePolicy {
    pub fn load(root: &Path) -> Result<Self, io::Error> {
        let root = absolute(root)?;
        let ignore_file = root.join(IGNORE_FILE_NAME);
        let matcher = if ignore_file.exists() {
            let mut builder = GitignoreBuilder::new(&root);
            if let Some(error) = builder.add(&ignore_file) {
                return Err(io::Error::other(error));
            }
            Some(builder.build().map_err(io::Error::other)?)
        } else {
            None
        };
        Ok(Self { root, matcher })
    }

    pub fn is_ignore_file(relative: &Path) -> bool {
        if cfg!(windows) {
            relative
                .as_os_str()
                .eq_ignore_ascii_case(std::ffi::OsStr::new(IGNORE_FILE_NAME))
        } else {
            relative == Path::new(IGNORE_FILE_NAME)
        }
    }

    pub fn ignored(&self, path: &Path, is_dir: bool) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return true;
        };
        if relative.as_os_str().is_empty() {
            return false;
        }
        let directory = if is_dir {
            relative
        } else {
            relative.parent().unwrap_or(relative)
        };
        if contains_ignored_directory(relative)
            || directory.ancestors().any(go_module_cache_entry)
            || (!is_dir && go_test_input(relative))
        {
            return true;
        }
        let Some(matcher) = self.matcher.as_ref() else {
            return false;
        };
        let mut parent = relative.parent();
        while let Some(value) = parent {
            if value.as_os_str().is_empty() {
                break;
            }
            if matcher.matched(self.root.join(value), true).is_ignore() {
                return true;
            }
            parent = value.parent();
        }
        matcher.matched(path, is_dir).is_ignore()
    }

    /// Enumerate a directory during top-down adapter discovery, before parsing or resolving names.
    pub(crate) fn entries(&self, directory: &Path) -> io::Result<Vec<std::fs::DirEntry>> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            if !self.ignored_direct_child(
                &entry.path(),
                &entry.file_name().to_string_lossy(),
                entry.file_type()?.is_dir(),
            ) {
                entries.push(entry);
            }
        }
        entries.sort_by_key(std::fs::DirEntry::file_name);
        Ok(entries)
    }

    /// Fast check for a direct child during a top-down traversal where every
    /// ancestor directory has already been checked and pruned if ignored.
    pub fn ignored_direct_child(&self, path: &Path, name: &str, is_dir: bool) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return true;
        };
        if is_dir {
            if ignored_directory(name) || go_module_cache_entry(relative) {
                return true;
            }
        } else if go_test_input(relative) {
            return true;
        }
        let Some(matcher) = self.matcher.as_ref() else {
            return false;
        };
        matcher.matched(path, is_dir).is_ignore()
    }
}

pub fn ignored_directory(name: &str) -> bool {
    IGNORED_DIRECTORIES.contains(&name)
}

// A project may own a package named pkg/mod. Only prune extracted module versions.
pub fn go_module_cache_entry(relative: &Path) -> bool {
    let Some(name) = relative.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    name.rsplit_once("@v")
        .is_some_and(|(_, version)| version.starts_with(|c: char| c.is_ascii_digit()))
        && relative.ancestors().any(|path| path.ends_with("pkg/mod"))
}

// Other languages can legitimately use files under testdata.
fn go_test_input(relative: &Path) -> bool {
    let Some(name) = relative.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    (name.ends_with(".go") || matches!(name, "go.mod" | "go.sum"))
        && relative.iter().any(|part| part == "testdata")
}

fn contains_ignored_directory(path: &Path) -> bool {
    path.components()
        .any(|component| ignored_directory(component.as_os_str().to_string_lossy().as_ref()))
}

fn absolute(path: &Path) -> Result<PathBuf, io::Error> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    std::env::current_dir().map(|current| current.join(path))
}
