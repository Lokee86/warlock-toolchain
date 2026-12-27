use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::path::{Path, PathBuf};

use super::RepositoryError;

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

pub struct IgnorePolicy {
    root: PathBuf,
    matcher: Option<Gitignore>,
    custom_state: Option<PathBuf>,
}

impl IgnorePolicy {
    pub fn load(root: &Path) -> Result<Self, RepositoryError> {
        let root = absolute(root)?;
        let ignore_file = root.join(IGNORE_FILE_NAME);
        let matcher = if ignore_file.exists() {
            let mut builder = GitignoreBuilder::new(&root);
            if let Some(error) = builder.add(&ignore_file) {
                return Err(RepositoryError::new(error.to_string()));
            }
            Some(
                builder
                    .build()
                    .map_err(|error| RepositoryError::new(error.to_string()))?,
            )
        } else {
            None
        };
        // Exclude a checkout-local override from both full and targeted walks.
        // In particular, a Rust scope may contain its own copy of Cargo.toml.
        let custom_state = std::env::var_os("LEXICON_STATE_DIR")
            .filter(|path| !path.is_empty())
            .and_then(|_| {
                let state = crate::state_root(&root).canonicalize().ok()?;
                let canonical_root = root.canonicalize().ok()?;
                let relative = state.strip_prefix(&canonical_root).ok()?;
                (!relative.as_os_str().is_empty()).then(|| root.join(relative))
            });
        Ok(Self {
            root,
            matcher,
            custom_state,
        })
    }

    pub(crate) fn is_ignore_file(relative: &Path) -> bool {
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
        if self
            .custom_state
            .as_ref()
            .is_some_and(|state| path.starts_with(state))
            || contains_ignored_directory(relative)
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

    /// Fast check for a direct child during a top-down traversal where every
    /// ancestor directory has already been checked and pruned if ignored.
    pub(crate) fn ignored_direct_child(&self, path: &Path, name: &str, is_dir: bool) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return true;
        };
        if is_dir {
            if ignored_directory(name)
                || self.custom_state.as_deref() == Some(path)
                || go_module_cache_entry(relative)
            {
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
pub(crate) fn go_module_cache_entry(relative: &Path) -> bool {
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

fn absolute(path: &Path) -> Result<PathBuf, RepositoryError> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    std::env::current_dir()
        .map(|current| current.join(path))
        .map_err(RepositoryError::from)
}
