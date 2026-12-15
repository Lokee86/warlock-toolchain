use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::PitlordError;
use crate::graph::{Graph, Node};
use crate::path::posix_clean;

pub const COMPLEXITY_RATCHET_VERSION: u32 = 1;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ComplexityMeasurement {
    pub path: String,
    pub symbol: String,
    pub qualified_name: String,
    pub start_line: u32,
    pub end_line: u32,
    pub complexity: usize,
    pub decision_points: usize,
}

impl ComplexityMeasurement {
    /// Canonical stable key for baseline/ratchet matching (`<posix-path>#<symbol>`).
    pub fn key(&self) -> String {
        format!("{}#{}", self.path, self.symbol)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComplexityRatchet {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RatchetDecision {
    Pass,
    WithinRatchet { ceiling: usize },
    Regressed { ceiling: usize, measured: usize },
    ExceededNew { max_complexity: usize, measured: usize },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RatchetUpdate {
    pub added: usize,
    pub tightened: usize,
    pub removed: usize,
    pub regressed: Vec<(String, usize, usize)>,
}

impl RatchetUpdate {
    pub fn changed(&self) -> bool {
        self.added > 0 || self.tightened > 0 || self.removed > 0
    }
}

impl ComplexityRatchet {
    pub fn load(path: &Path) -> Result<Self, PitlordError> {
        if !path.exists() {
            return Ok(Self {
                version: COMPLEXITY_RATCHET_VERSION,
                entries: BTreeMap::new(),
            });
        }
        let raw = fs::read_to_string(path).map_err(|err| {
            PitlordError::io(format!(
                "read complexity ratchet {}: {err}",
                path.display()
            ))
        })?;
        let mut doc: Self = serde_json::from_str(&raw).map_err(|err| {
            PitlordError::policy(format!(
                "parse complexity ratchet {}: {err}",
                path.display()
            ))
        })?;
        if doc.version == 0 {
            doc.version = COMPLEXITY_RATCHET_VERSION;
        }
        if doc.version != COMPLEXITY_RATCHET_VERSION {
            return Err(PitlordError::policy(format!(
                "unsupported complexity ratchet version {}",
                doc.version
            )));
        }
        Ok(doc)
    }

    pub fn save(&self, path: &Path) -> Result<(), PitlordError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                PitlordError::io(format!(
                    "create ratchet directory {}: {err}",
                    parent.display()
                ))
            })?;
        }
        let doc = Self {
            version: COMPLEXITY_RATCHET_VERSION,
            entries: self.entries.clone(),
        };
        let encoded = serde_json::to_string_pretty(&doc).map_err(|err| {
            PitlordError::io(format!("encode complexity ratchet: {err}"))
        })?;
        fs::write(path, format!("{encoded}\n")).map_err(|err| {
            PitlordError::io(format!(
                "write complexity ratchet {}: {err}",
                path.display()
            ))
        })
    }

    pub fn evaluate_entry(
        &self,
        key: &str,
        measured: usize,
        max_complexity: usize,
    ) -> RatchetDecision {
        if measured <= max_complexity {
            return RatchetDecision::Pass;
        }
        match self.entries.get(key).copied() {
            Some(ceiling) if measured <= ceiling => RatchetDecision::WithinRatchet { ceiling },
            Some(ceiling) => RatchetDecision::Regressed { ceiling, measured },
            None => RatchetDecision::ExceededNew {
                max_complexity,
                measured,
            },
        }
    }

    /// Ratchets the baseline against current `measurements`:
    /// - Removes entries that dropped to `<= max_complexity` or no longer exist.
    /// - Tightens entries whose measured complexity decreased (never raises a ceiling).
    /// - Records regressions when measured complexity exceeds an existing ceiling.
    /// - When `seed_missing` is true, records newly discovered over-threshold functions
    ///   at their current complexity (used when initializing a ratchet on a legacy repo).
    pub fn ratchet(
        &mut self,
        measurements: &[ComplexityMeasurement],
        max_complexity: usize,
        seed_missing: bool,
    ) -> RatchetUpdate {
        let mut update = RatchetUpdate::default();
        let mut live_keys = BTreeSet::new();

        for m in measurements {
            let key = m.key();
            live_keys.insert(key.clone());
            if let Some(&ceiling) = self.entries.get(&key) {
                if m.complexity <= max_complexity {
                    self.entries.remove(&key);
                    update.removed += 1;
                } else if m.complexity < ceiling {
                    self.entries.insert(key, m.complexity);
                    update.tightened += 1;
                } else if m.complexity > ceiling {
                    update.regressed.push((key, ceiling, m.complexity));
                }
            } else if seed_missing && m.complexity > max_complexity {
                self.entries.insert(key, m.complexity);
                update.added += 1;
            }
        }

        let stale: Vec<String> = self
            .entries
            .keys()
            .filter(|k| !live_keys.contains(*k))
            .cloned()
            .collect();
        for key in stale {
            self.entries.remove(&key);
            update.removed += 1;
        }

        update
    }
}

pub fn is_callable_kind(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "function" | "method" | "constructor" | "closure" | "lambda"
    )
}

/// Measures cyclomatic complexity for every spanned callable node in `graph`
/// by slicing the corresponding source lines under `repo_root`.
pub fn measure_graph_complexity(
    graph: &Graph,
    repo_root: &Path,
    path_prefix: &str,
) -> Vec<ComplexityMeasurement> {
    let prefix = {
        let cleaned = posix_clean(path_prefix);
        if cleaned.is_empty() || cleaned == "." {
            String::new()
        } else {
            cleaned
        }
    };
    let mut by_file: BTreeMap<String, Vec<&Node>> = BTreeMap::new();

    for node in &graph.sources {
        if !is_callable_kind(&node.kind) || node.path.is_empty() {
            continue;
        }
        let norm_path = posix_clean(&node.path);
        if !prefix.is_empty()
            && norm_path != prefix
            && !norm_path.starts_with(&format!("{prefix}/"))
        {
            continue;
        }
        if node.span.is_none() {
            continue;
        }
        by_file.entry(norm_path).or_default().push(node);
    }

    let mut results = Vec::new();
    for (rel_path, nodes) in by_file {
        let abs = repo_root.join(&rel_path);
        let Ok(content) = fs::read_to_string(&abs) else {
            continue;
        };
        let lines: Vec<&str> = content.lines().collect();
        if lines.is_empty() {
            continue;
        }
        let ext = Path::new(&rel_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");

        for node in nodes {
            let Some(span) = &node.span else {
                continue;
            };
            let start = span.start_line.max(1) as usize;
            let end = span.end_line.max(span.start_line).max(1) as usize;
            if start > lines.len() {
                continue;
            }
            let clamped_end = end.min(lines.len());
            let slice = lines[start - 1..clamped_end].join("\n");
            let complexity = compute_cyclomatic_complexity(&slice, ext);
            let symbol = if node.name.is_empty() {
                node.identity.clone()
            } else {
                node.name.clone()
            };
            let qualified_name = if node.identity.is_empty() {
                symbol.clone()
            } else {
                node.identity.clone()
            };
            results.push(ComplexityMeasurement {
                path: rel_path.clone(),
                symbol,
                qualified_name,
                start_line: span.start_line.max(1),
                end_line: clamped_end as u32,
                complexity,
                decision_points: complexity.saturating_sub(1),
            });
        }
    }

    results.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.start_line.cmp(&b.start_line))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    results
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum LangFamily {
    CLike,
    Rust,
    Python,
    Ruby,
    LotusScript,
}

fn lang_family(ext: &str) -> LangFamily {
    match ext.to_ascii_lowercase().as_str() {
        "rs" => LangFamily::Rust,
        "py" | "pyi" => LangFamily::Python,
        "rb" => LangFamily::Ruby,
        "lss" | "ls" => LangFamily::LotusScript,
        _ => LangFamily::CLike,
    }
}

/// Computes McCabe cyclomatic complexity (`1 + decision_points`) for a function
/// source slice, ignoring comments and string/character literals.
pub fn compute_cyclomatic_complexity(source: &str, ext: &str) -> usize {
    let family = lang_family(ext);
    let cleaned = strip_comments_and_strings(source, family);
    let bytes = cleaned.as_bytes();
    let mut decisions = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        // Two-character logical / match-arm operators.
        if i + 1 < bytes.len() {
            let pair = [b, bytes[i + 1]];
            match family {
                LangFamily::Rust => {
                    if pair == *b"&&" || pair == *b"||" || pair == *b"=>" {
                        decisions += 1;
                        i += 2;
                        continue;
                    }
                }
                LangFamily::CLike | LangFamily::Ruby => {
                    if pair == *b"&&" || pair == *b"||" {
                        decisions += 1;
                        i += 2;
                        continue;
                    }
                }
                LangFamily::Python | LangFamily::LotusScript => {}
            }
        }
        // Single-character ternary `?` in C-like languages (skip `?.` and `??`).
        if family == LangFamily::CLike && b == b'?' {
            let next = bytes.get(i + 1).copied().unwrap_or(0);
            if next != b'.' && next != b'?' {
                decisions += 1;
            }
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &cleaned[start..i];
            if is_decision_keyword(word, family) {
                decisions += 1;
            }
            continue;
        }
        i += 1;
    }

    1 + decisions
}

fn is_decision_keyword(word: &str, family: LangFamily) -> bool {
    match family {
        LangFamily::Rust => matches!(word, "if" | "for" | "while"),
        LangFamily::CLike => matches!(word, "if" | "for" | "while" | "case" | "catch"),
        LangFamily::Python => matches!(word, "if" | "elif" | "for" | "while" | "except" | "and" | "or" | "case"),
        LangFamily::Ruby => matches!(word, "if" | "elsif" | "unless" | "for" | "while" | "until" | "when" | "rescue"),
        LangFamily::LotusScript => {
            matches!(
                word.to_ascii_lowercase().as_str(),
                "if" | "elseif" | "for" | "while" | "case" | "and" | "or"
            )
        }
    }
}

fn strip_comments_and_strings(source: &str, family: LangFamily) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        // Line comments
        if matches!(family, LangFamily::Rust | LangFamily::CLike)
            && b == b'/'
            && bytes.get(i + 1) == Some(&b'/')
        {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if matches!(family, LangFamily::Python | LangFamily::Ruby) && b == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if family == LangFamily::LotusScript && b == b'\'' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comments `/* ... */`
        if matches!(family, LangFamily::Rust | LangFamily::CLike)
            && b == b'/'
            && bytes.get(i + 1) == Some(&b'*')
        {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push(' ');
            continue;
        }
        // Rust raw strings `r#"..."#`
        if family == LangFamily::Rust
            && b == b'r'
            && let Some(end_idx) = skip_rust_raw_string(bytes, i)
        {
            i = end_idx;
            out.push(' ');
            continue;
        }
        // Double-quoted or backtick strings
        if b == b'"' || (family == LangFamily::CLike && b == b'`') {
            let quote = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && quote != b'`' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(' ');
            continue;
        }
        // Single-quoted strings/chars (skip Rust lifetimes like `'a`)
        if b == b'\'' && family != LangFamily::LotusScript {
            if family == LangFamily::Rust {
                // Only treat as char literal if closed within 4 bytes (`'x'` or `'\n'`).
                let next_is_escape = bytes.get(i + 1) == Some(&b'\\');
                let close_offset = if next_is_escape { 3 } else { 2 };
                if bytes.get(i + close_offset) == Some(&b'\'') {
                    i += close_offset + 1;
                    out.push(' ');
                    continue;
                }
                out.push('\'');
                i += 1;
                continue;
            }
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == b'\'' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(' ');
            continue;
        }

        out.push(b as char);
        i += 1;
    }
    out
}

fn skip_rust_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start + 1;
    let mut hashes = 0usize;
    while j < bytes.len() && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if bytes.get(j) != Some(&b'"') {
        return None;
    }
    j += 1;
    while j < bytes.len() {
        if bytes[j] == b'"' {
            let mut k = j + 1;
            let mut matched = 0usize;
            while matched < hashes && k < bytes.len() && bytes[k] == b'#' {
                matched += 1;
                k += 1;
            }
            if matched == hashes {
                return Some(k);
            }
        }
        j += 1;
    }
    Some(bytes.len())
}

/// Wildcard-aware pattern matcher (`*` matches any substring) used for
/// `ignore_functions` and file path exclusions.
pub fn matches_wildcard(pattern: &str, candidate: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if !pattern.contains('*') {
        return pattern == candidate;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0usize;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 {
            if !candidate.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if idx == parts.len() - 1 {
            if !candidate[pos..].ends_with(part) {
                return false;
            }
            return true;
        } else if let Some(found) = candidate[pos..].find(part) {
            pos += found + part.len();
        } else {
            return false;
        }
    }
    true
}

/// Returns true if `measurement` matches any `ignore_functions` pattern
/// (checked against `symbol`, `qualified_name`, and `path#symbol`).
pub fn is_ignored_function(measurement: &ComplexityMeasurement, patterns: &[String]) -> bool {
    let key = measurement.key();
    patterns.iter().any(|pat| {
        let pat = pat.trim();
        !pat.is_empty()
            && (matches_wildcard(pat, &measurement.symbol)
                || matches_wildcard(pat, &measurement.qualified_name)
                || matches_wildcard(pat, &key))
    })
}
