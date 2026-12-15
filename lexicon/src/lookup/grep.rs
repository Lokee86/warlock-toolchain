use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use regex::RegexBuilder;
use serde::Serialize;

use super::{LookupNode, SnapshotLookup};

pub const DEFAULT_GREP_LIMIT: usize = 300;
pub const MAX_GREP_LIMIT: usize = 1_000;
const MAX_HIT_CHARS: usize = 160;

#[derive(Debug, Clone)]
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
pub struct GrepTruncated {
    pub files: usize,
    pub hits: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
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
    /// edge count (`in_degree`) descending, then `path` ascending.
    pub fn grep(
        &self,
        repository_root: &Path,
        options: &GrepOptions,
    ) -> Result<GrepResult, String> {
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

        let mut indexed_files: BTreeSet<String> = BTreeSet::new();
        let mut symbols_by_file: HashMap<String, Vec<SymbolSpan<'_>>> = HashMap::new();

        for node in self.nodes.values() {
            let path = normalize_path(&node.node.path);
            if path.is_empty() || path.starts_with('.') {
                continue;
            }
            if let Some(prefix) = prefix.as_deref()
                && !path_under_prefix(&path, prefix)
            {
                continue;
            }
            indexed_files.insert(path.clone());
            if node.node.kind != "file"
                && node.node.kind != "repository"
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

        let files_searched = indexed_files.len();
        let mut total_hits = 0usize;
        let mut truncated = GrepTruncated::default();
        let mut groups_map: BTreeMap<(String, Option<String>), GrepGroup> = BTreeMap::new();

        for rel_path in indexed_files {
            let full_path = repository_root.join(&rel_path);
            let Ok(content) = fs::read_to_string(&full_path) else {
                truncated.files += 1;
                continue;
            };
            let spans = symbols_by_file.get(&rel_path).map(Vec::as_slice).unwrap_or(&[]);
            for (index, line_text) in content.lines().enumerate() {
                if !regex.is_match(line_text) {
                    continue;
                }
                if total_hits >= max_hits {
                    truncated.hits += 1;
                    continue;
                }
                total_hits += 1;
                let line_number = (index + 1) as u64;
                let enclosing = innermost_enclosing(spans, line_number);
                let key = (
                    rel_path.clone(),
                    enclosing.map(|span| span.node.node.id.clone()),
                );
                let group = groups_map.entry(key).or_insert_with(|| match enclosing {
                    Some(span) => GrepGroup {
                        symbol: Some(GrepSymbolRef {
                            id: span.node.node.id.clone(),
                            qualified_name: span.node.node.qualified_name.clone(),
                            kind: span.node.node.kind.clone(),
                            path: rel_path.clone(),
                            start_line: span.start_line,
                            end_line: span.end_line,
                        }),
                        path: rel_path.clone(),
                        in_degree: in_degree
                            .get(span.node.node.id.as_str())
                            .copied()
                            .unwrap_or(0),
                        hits: Vec::new(),
                    },
                    None => GrepGroup {
                        symbol: None,
                        path: rel_path.clone(),
                        in_degree: 0,
                        hits: Vec::new(),
                    },
                });
                group.hits.push(GrepHit {
                    line: line_number,
                    text: cap_line(line_text.trim()),
                });
            }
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
}

fn innermost_enclosing<'a>(spans: &[SymbolSpan<'a>], line: u64) -> Option<SymbolSpan<'a>> {
    let mut best: Option<SymbolSpan<'a>> = None;
    for &span in spans {
        if span.start_line > line {
            break;
        }
        if line <= span.end_line {
            let width = span.end_line - span.start_line;
            let replace = match best {
                None => true,
                Some(current) => {
                    let current_width = current.end_line - current.start_line;
                    width < current_width
                        || (width == current_width && span.start_line > current.start_line)
                }
            };
            if replace {
                best = Some(span);
            }
        }
    }
    best
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

fn normalize_prefix(prefix: &str) -> String {
    normalize_path(prefix).trim_end_matches('/').to_owned()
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
