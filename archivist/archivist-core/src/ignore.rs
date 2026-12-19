use std::fs;
use std::path::Path;

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::diagnostics::ArchivistError;

pub const IGNORE_FILE_NAME: &str = ".docignore";

const DEFAULT_IGNORED_DIRS: &[&str] = &[
    // Warlock toolchain & legacy state directories
    ".warlock",
    ".lexicon",
    ".arcana",
    ".pitlord",
    ".archivist",
    ".ddocs",
    ".demon-docs",
    ".grimoire",
    ".homunculus",
    ".cantrip",
    ".incubus",
    ".ritual",
    // VCS & worktrees
    ".git",
    ".hg",
    ".svn",
    ".worktrees",
    ".workingtrees",
    // Notes, editors & IDE metadata
    ".obsidian",
    ".vscode",
    ".idea",
    ".vs",
    ".zed",
    ".fleet",
    // AI agent / coding assistant metadata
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
    // Build & dependency caches
    "node_modules",
    "vendor",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
];

#[derive(Debug, Clone)]
pub struct IgnoreMatcher {
    rules: Vec<IgnoreRule>,
}

#[derive(Debug, Clone)]
struct IgnoreRule {
    negated: bool,
    dir_only: bool,
    matcher: GlobSet,
}

impl IgnoreMatcher {
    pub fn load(repo_root: &Path, extra_excludes: &[String]) -> Result<Self, ArchivistError> {
        let mut lines = Vec::new();
        let ignore_path =
            crate::verify_no_symlink_components(repo_root, Path::new(IGNORE_FILE_NAME))?;
        if ignore_path.is_file() {
            let content = fs::read_to_string(&ignore_path)?;
            lines.extend(content.lines().map(str::to_owned));
        }
        lines.extend(extra_excludes.iter().cloned());
        Self::from_patterns(&lines)
    }

    pub fn from_patterns(patterns: &[String]) -> Result<Self, ArchivistError> {
        let mut rules = Vec::new();
        for raw in patterns {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (negated, rest) = match trimmed.strip_prefix('!') {
                Some(r) => (true, r.trim()),
                None => (false, trimmed),
            };
            if rest.is_empty() {
                continue;
            }
            let dir_only = rest.ends_with('/');
            let normalized = rest.trim_matches('/').replace('\\', "/");
            let mut builder = GlobSetBuilder::new();
            let add_glob = |b: &mut GlobSetBuilder, pat: &str| -> Result<(), ArchivistError> {
                let glob = Glob::new(pat).map_err(|err| {
                    ArchivistError::InvalidConfig(format!("invalid ignore pattern '{pat}': {err}"))
                })?;
                b.add(glob);
                Ok(())
            };
            if normalized.contains('/') {
                add_glob(&mut builder, &normalized)?;
                add_glob(&mut builder, &format!("{normalized}/**"))?;
            } else {
                add_glob(&mut builder, &normalized)?;
                add_glob(&mut builder, &format!("**/{normalized}"))?;
                add_glob(&mut builder, &format!("**/{normalized}/**"))?;
            }
            let matcher = builder
                .build()
                .map_err(|err| ArchivistError::InvalidConfig(err.to_string()))?;
            rules.push(IgnoreRule {
                negated,
                dir_only,
                matcher,
            });
        }
        Ok(Self { rules })
    }

    pub fn is_ignored(&self, rel_path: &str, is_dir: bool) -> bool {
        let normalized = rel_path
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_owned();
        if normalized
            .split('/')
            .any(|seg| DEFAULT_IGNORED_DIRS.contains(&seg))
        {
            return true;
        }
        let mut ignored = false;
        for rule in &self.rules {
            if rule.dir_only && !is_dir {
                if let Some((parent, _)) = normalized.rsplit_once('/')
                    && rule.matcher.is_match(parent)
                {
                    ignored = !rule.negated;
                }
                continue;
            }
            if rule.matcher.is_match(&normalized) {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}
