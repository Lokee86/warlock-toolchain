mod decisions;
mod fallback;
mod syntax;

use atomicwrites::{AllowOverwrite, AtomicFile};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::PitlordError;
use crate::graph::{Graph, Node};
use crate::path::posix_clean;

/// Resolve an input or baseline under the checkout without traversing redirects.
pub fn repository_file(root: &Path, relative: &str) -> Result<PathBuf, PitlordError> {
    let mut path = root.to_path_buf();
    let invalid = || PitlordError::policy(format!("unsafe repository file: {relative}"));
    if relative.is_empty() || relative.contains([':', '\\']) {
        return Err(invalid());
    }
    for component in Path::new(relative).components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(part) => path.push(part),
            _ => return Err(invalid()),
        }
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                #[cfg(windows)]
                let redirected = {
                    use std::os::windows::fs::MetadataExt;
                    meta.file_attributes() & 0x0400 != 0
                };
                #[cfg(not(windows))]
                let redirected = meta.is_symlink();
                if redirected || (!meta.is_dir() && !meta.is_file()) {
                    return Err(invalid());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(PitlordError::io(format!("inspect {relative}: {err}"))),
        }
    }
    if path == root || path.is_dir() {
        return Err(invalid());
    }
    Ok(path)
}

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
    WithinRatchet {
        ceiling: usize,
    },
    Regressed {
        ceiling: usize,
        measured: usize,
    },
    ExceededNew {
        max_complexity: usize,
        measured: usize,
    },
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
        if !path
            .try_exists()
            .map_err(|e| PitlordError::io(e.to_string()))?
        {
            return Ok(Self {
                version: COMPLEXITY_RATCHET_VERSION,
                entries: BTreeMap::new(),
            });
        }
        let raw = fs::read_to_string(path).map_err(|err| {
            PitlordError::io(format!("read complexity ratchet {}: {err}", path.display()))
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
        let encoded = serde_json::to_string_pretty(&doc)
            .map_err(|err| PitlordError::io(format!("encode complexity ratchet: {err}")))?;
        AtomicFile::new(path, AllowOverwrite)
            .write(|file| {
                writeln!(file, "{encoded}")?;
                file.sync_all()
            })
            .map_err(|err| {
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
        self.update(measurements, max_complexity, seed_missing, true)
    }

    pub fn tighten_observed(
        &mut self,
        measurements: &[ComplexityMeasurement],
        max_complexity: usize,
    ) -> RatchetUpdate {
        self.update(measurements, max_complexity, false, false)
    }

    fn update(
        &mut self,
        measurements: &[ComplexityMeasurement],
        max_complexity: usize,
        seed_missing: bool,
        prune: bool,
    ) -> RatchetUpdate {
        let mut update = RatchetUpdate::default();
        let mut live_keys = BTreeSet::new();

        // Overloads can share a path and symbol. Only tighten to the largest measurement.
        let mut maxima = BTreeMap::new();
        for m in measurements {
            let slot = maxima.entry(m.key()).or_insert(m);
            if m.complexity > slot.complexity {
                *slot = m;
            }
        }
        for (key, m) in maxima {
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

        if !prune {
            return update;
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
    // Exploratory scans can run against a detached snapshot without a checkout.
    measure_sources(graph, repo_root, path_prefix, |_| true, false, |_, _| true).unwrap_or_default()
}

pub fn measure_sources(
    graph: &Graph,
    repo_root: &Path,
    path_prefix: &str,
    includes: impl Fn(&str) -> bool,
    require_source: bool,
    matches_snapshot: impl Fn(&str, &[u8]) -> bool,
) -> Result<Vec<ComplexityMeasurement>, PitlordError> {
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
        if node.span.is_none() || !includes(&norm_path) {
            continue;
        }
        by_file.entry(norm_path).or_default().push(node);
    }

    let mut results = Vec::new();
    for (rel_path, nodes) in by_file {
        let read = || {
            let path = repository_file(repo_root, &rel_path)?;
            fs::read_to_string(path).map_err(|e| PitlordError::io(format!("read {rel_path}: {e}")))
        };
        let content = match read() {
            Ok(content) => content,
            Err(err) if require_source => return Err(err),
            Err(_) => continue,
        };
        if !matches_snapshot(&rel_path, content.as_bytes()) {
            return Err(PitlordError::policy(format!(
                "stale or missing snapshot digest for {rel_path}; run `arcana scan`"
            )));
        }
        let recorded = graph.source_languages.get(&rel_path).map(String::as_str);
        measure_file(
            &mut results,
            &rel_path,
            &content,
            nodes,
            require_source,
            recorded,
        )?;
    }

    results.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.start_line.cmp(&b.start_line))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    Ok(results)
}

fn measure_file(
    results: &mut Vec<ComplexityMeasurement>,
    rel_path: &str,
    content: &str,
    nodes: Vec<&Node>,
    require_source: bool,
    recorded: Option<&str>,
) -> Result<(), PitlordError> {
    let lines: Vec<&str> = content.lines().collect();
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");

    let mut parsed = syntax::Syntax::new(content, ext, recorded);
    for node in nodes {
        let Some(span) = &node.span else {
            continue;
        };
        let start = span.start_line.max(1) as usize;
        let end = span.end_line.max(span.start_line).max(1) as usize;
        if start > lines.len() || end > lines.len() {
            if require_source {
                return Err(PitlordError::policy(format!(
                    "source span is stale: {rel_path}:{start}"
                )));
            }
            continue;
        }
        let complexity = parsed
            .as_mut()
            .and_then(|file| file.score_span(span, results.len()))
            .unwrap_or_else(|| {
                compute_cyclomatic_complexity(&lines[start - 1..end].join("\n"), ext)
            });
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
            path: rel_path.to_owned(),
            symbol,
            qualified_name,
            start_line: span.start_line.max(1),
            end_line: end as u32,
            complexity,
            decision_points: complexity.saturating_sub(1),
        });
    }
    if let Some(file) = parsed {
        file.append_nested(content, results);
    }
    Ok(())
}

/// Estimate cyclomatic complexity for a callable or snippet, excluding nested bodies.
pub fn compute_cyclomatic_complexity(source: &str, ext: &str) -> usize {
    syntax::Syntax::new(source, ext, None)
        .map_or_else(|| fallback::estimate(source, ext), |parsed| parsed.score())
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
