use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::Path;

use regex::RegexBuilder;
use serde::Serialize;

use super::{LookupError, LookupNode, SnapshotLookup};
use crate::repository::source_state::is_symlink_or_reparse;

pub const DEFAULT_GREP_LIMIT: usize = 300;
pub const MAX_GREP_LIMIT: usize = 1_000;
const MAX_HIT_CHARS: usize = 160;
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
/// Search one match per line. The hit budget is clamped to 1..=1000.
pub struct GrepOptions {
    pub pattern: String,
    pub fixed: bool,
    pub ignore_case: bool,
    pub path_prefix: Option<String>,
    pub max_hits: usize,
}

impl Default for GrepOptions {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            fixed: false,
            ignore_case: false,
            path_prefix: None,
            max_hits: DEFAULT_GREP_LIMIT,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GrepHit {
    pub line: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GrepSymbolRef {
    pub id: String,
    pub qualified_name: String,
    pub kind: String,
    pub path: String,
    pub start_line: u64,
    pub end_line: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GrepGroup {
    pub symbol: Option<GrepSymbolRef>,
    pub path: String,
    pub in_degree: usize,
    pub hits: Vec<GrepHit>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
/// Files skipped before search and matching lines omitted by the hit budget.
pub struct GrepTruncated {
    pub files: usize,
    pub hits: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
/// Counts cover verified files searched and matching lines retained.
pub struct GrepResult {
    pub pattern: String,
    pub files_searched: usize,
    pub total_hits: usize,
    pub groups: Vec<GrepGroup>,
    pub truncated: GrepTruncated,
}

#[derive(Clone, Copy)]
struct SymbolSpan<'a> {
    node: &'a LookupNode,
    start_line: u64,
    end_line: u64,
}

impl SnapshotLookup {
    /// Regex or literal search over the snapshot's indexed source files, with
    /// hits grouped by their innermost enclosing symbol and ranked by incoming
    /// edge count (in_degree) descending, then path and line ascending.
    /// Requires a full lookup. No refresh is performed. Only regular UTF-8
    /// files with matching manifest digests are searched. Missing, changed,
    /// redirected, unreadable or oversized (>64 MiB) sources count toward truncated.files.
    /// The limit selects the highest ranked lines across all verified files.
    pub fn grep(
        &self,
        repository_root: &Path,
        options: &GrepOptions,
    ) -> Result<GrepResult, String> {
        if !self.relationships_loaded {
            return Err(LookupError::RelationshipsNotLoaded.to_string());
        }
        if options.pattern.is_empty() {
            return Err("grep requires a non-empty pattern".to_owned());
        }
        let max_hits = options.max_hits.clamp(1, MAX_GREP_LIMIT);
        let source_pattern = if options.fixed {
            regex::escape(&options.pattern)
        } else {
            options.pattern.clone()
        };
        let regex = RegexBuilder::new(&source_pattern)
            .case_insensitive(options.ignore_case)
            .build()
            .map_err(|error| format!("invalid grep pattern: {error}"))?;

        let prefix = options
            .path_prefix
            .as_deref()
            .map(normalize_prefix)
            .filter(|value| !value.is_empty());

        let mut in_degree: HashMap<&str, usize> = HashMap::new();
        for stored in &self.edges {
            *in_degree.entry(stored.record.target.as_str()).or_default() += 1;
        }

        let root = fs::canonicalize(repository_root).map_err(|error| {
            format!("resolve repository {}: {error}", repository_root.display())
        })?;
        let indexed_files = self.indexed_files(prefix.as_deref());
        let symbols_by_file = self.symbols_by_file(&indexed_files);
        let mut files_searched = 0;
        let mut truncated = GrepTruncated::default();
        let mut retained = BTreeMap::new();
        for (path, expected) in &indexed_files {
            let Some(content) = expected.and_then(|digest| verified_source(&root, path, digest))
            else {
                truncated.files += 1;
                continue;
            };
            files_searched += 1;
            let spans = symbols_by_file.get(path).map(Vec::as_slice).unwrap_or(&[]);
            let mut pending = spans.iter().copied().peekable();
            let mut active = Vec::new();
            for (index, text) in content.lines().enumerate() {
                if !regex.is_match(text) {
                    continue;
                }
                let line = (index + 1) as u64;
                while let Some(span) = pending.next_if(|s| s.start_line <= line) {
                    active.push(span);
                }
                active.retain(|s| s.end_line >= line);
                let enclosing = active
                    .iter()
                    .copied()
                    .min_by_key(|s| (s.end_line - s.start_line, Reverse(s.start_line)));
                let degree = enclosing
                    .and_then(|s| in_degree.get(s.node.node.id.as_str()))
                    .copied()
                    .unwrap_or(0);
                let key = (Reverse(degree), path, line);
                if retained.len() == max_hits {
                    truncated.hits += 1;
                    if retained
                        .last_key_value()
                        .is_some_and(|(last, _)| key >= *last)
                    {
                        continue;
                    }
                    retained.pop_last();
                }
                retained.insert(key, (enclosing, cap_line(text.trim())));
            }
        }

        let total_hits = retained.len();
        let mut groups_map = BTreeMap::new();
        for ((Reverse(in_degree), path, line), (enclosing, text)) in retained {
            let key = (path, enclosing.map(|s| &s.node.node.id));
            let group = groups_map.entry(key).or_insert_with(|| GrepGroup {
                symbol: enclosing.map(|span| GrepSymbolRef {
                    id: span.node.node.id.clone(),
                    qualified_name: span.node.node.qualified_name.clone(),
                    kind: span.node.node.kind.clone(),
                    path: path.clone(),
                    start_line: span.start_line,
                    end_line: span.end_line,
                }),
                path: path.clone(),
                in_degree,
                hits: Vec::new(),
            });
            group.hits.push(GrepHit { line, text });
        }

        let mut groups: Vec<GrepGroup> = groups_map.into_values().collect();
        groups.sort_by(|left, right| {
            right
                .in_degree
                .cmp(&left.in_degree)
                .then_with(|| left.path.cmp(&right.path))
                .then_with(|| {
                    let left_line = left.symbol.as_ref().map(|s| s.start_line).unwrap_or(0);
                    let right_line = right.symbol.as_ref().map(|s| s.start_line).unwrap_or(0);
                    left_line.cmp(&right_line)
                })
        });

        Ok(GrepResult {
            pattern: options.pattern.clone(),
            files_searched,
            total_hits,
            groups,
            truncated,
        })
    }

    fn indexed_files(&self, prefix: Option<&str>) -> BTreeMap<String, Option<&str>> {
        let mut indexed_files = BTreeMap::new();
        for (path, digest) in &self.source_files {
            let path = normalize_path(path);
            if prefix.is_some_and(|p| !path_under_prefix(&path, p)) {
                continue;
            }
            let expected = indexed_files.entry(path).or_insert(Some(digest.as_str()));
            if *expected != Some(digest.as_str()) {
                *expected = None;
            }
        }
        indexed_files
    }

    fn symbols_by_file(
        &self,
        indexed_files: &BTreeMap<String, Option<&str>>,
    ) -> HashMap<String, Vec<SymbolSpan<'_>>> {
        let mut symbols_by_file: HashMap<String, Vec<SymbolSpan<'_>>> = HashMap::new();

        for node in self.nodes.iter() {
            let path = normalize_path(&node.node.path);
            if indexed_files.contains_key(&path)
                && !matches!(node.node.kind.as_str(), "file" | "repository" | "directory")
                && let Some(span) = &node.node.span
                && span.start_line > 0
                && span.end_line >= span.start_line
            {
                symbols_by_file.entry(path).or_default().push(SymbolSpan {
                    node,
                    start_line: span.start_line,
                    end_line: span.end_line,
                });
            }
        }

        for spans in symbols_by_file.values_mut() {
            spans.sort_by_key(|span| (span.start_line, span.end_line));
        }
        symbols_by_file
    }
}

fn resolve_source(root: &Path, relative: &str) -> Option<std::path::PathBuf> {
    let mut path = root.to_owned();
    for part in relative.split('/') {
        if part.is_empty() || matches!(part, "." | "..") || (cfg!(windows) && part.contains(':')) {
            return None;
        }
        path.push(part);
        if is_symlink_or_reparse(&fs::symlink_metadata(&path).ok()?) {
            return None;
        }
    }
    let resolved = fs::canonicalize(&path).ok()?;
    if !resolved.starts_with(root) || !resolved.is_file() {
        return None;
    }
    Some(resolved)
}

fn verified_source(root: &Path, relative: &str, digest: &str) -> Option<String> {
    let resolved = resolve_source(root, relative)?;
    let file = fs::File::open(resolved).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SOURCE_BYTES {
        return None;
    }
    // Bound the actual read as well, even if the file grows after inspection.
    let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
    file.take(metadata.len() + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != metadata.len() || crate::content_id(&bytes) != digest {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

fn normalize_prefix(prefix: &str) -> String {
    let path = normalize_path(prefix);
    if path == "." {
        String::new()
    } else {
        path.trim_end_matches('/').to_owned()
    }
}

fn path_under_prefix(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn cap_line(text: &str) -> String {
    if text.chars().count() <= MAX_HIT_CHARS {
        text.to_owned()
    } else {
        text.chars().take(MAX_HIT_CHARS).collect()
    }
}
