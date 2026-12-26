use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use archivist_core::config::CodemapConfig;
use archivist_core::markdown::parse_markdown;
use regex::Regex;
use serde::{Deserialize, Serialize};

static BACKTICK_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`([^`\r\n]+)`").unwrap());

const DEFAULT_CODEMAP_HEADINGS: &[&str] = &[
    "code map",
    "codemap",
    "implementation",
    "source files",
    "ownership",
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CodeTarget {
    File {
        path: String,
    },
    Folder {
        path: String,
    },
    Symbol {
        path: Option<String>,
        symbol: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodemapEntry {
    pub doc_path: PathBuf,
    pub section: String,
    pub line: usize,
    pub target: CodeTarget,
}

/// Extracts authored code targets (`file`, `folder/`, or `path#symbol` / `symbol::path`)
/// from codemap sections of a Markdown document.
pub fn extract_codemap_entries(
    doc_path: &Path,
    text: &str,
    config: &CodemapConfig,
) -> Vec<CodemapEntry> {
    let stem = doc_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("doc");
    let parsed = parse_markdown(text, stem);
    let headings: Vec<String> = if config.headings.is_empty() {
        DEFAULT_CODEMAP_HEADINGS
            .iter()
            .map(|h| (*h).to_owned())
            .collect()
    } else {
        config
            .headings
            .iter()
            .map(|h| h.to_ascii_lowercase())
            .collect()
    };

    let mut entries = Vec::new();
    if archivist_core::is_historical_document(doc_path, &parsed.title) {
        return entries;
    }
    for chunk in parsed.chunks {
        if is_historical_heading_path(&chunk.heading_path) {
            continue;
        }
        let leaf_heading = chunk
            .heading_path
            .rsplit(" > ")
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !headings.iter().any(|h| h == &leaf_heading) {
            continue;
        }
        for (offset, line) in archivist_core::markdown::prose_lines(&chunk.body) {
            let line_no = chunk.line + offset + 1;
            for cap in BACKTICK_TOKEN_RE.captures_iter(line) {
                let raw = cap[1].trim();
                if let Some(target) = parse_code_target(raw) {
                    entries.push(CodemapEntry {
                        doc_path: doc_path.to_path_buf(),
                        section: chunk.heading_path.clone(),
                        line: line_no,
                        target,
                    });
                }
            }
        }
    }
    entries
}

fn is_historical_heading_path(heading_path: &str) -> bool {
    heading_path
        .split(" > ")
        .any(|part| part.trim().to_ascii_lowercase().starts_with("historical"))
}

/// Verifies that every authored file/folder path in `entries` resolves to an
/// existing path under `repo_root`. Symbol-only targets without a path are
/// skipped. Emits `CODEMAP_MISSING_PATH` errors for dead targets.
pub fn verify_codemap_paths_on_disk(
    repo_root: &Path,
    entries: &[CodemapEntry],
) -> Vec<archivist_core::Diagnostic> {
    let mut diagnostics = Vec::new();
    for entry in entries {
        let rel = match &entry.target {
            CodeTarget::File { path } | CodeTarget::Folder { path } => Some(path.as_str()),
            CodeTarget::Symbol {
                path: Some(path), ..
            } => Some(path.as_str()),
            CodeTarget::Symbol { path: None, .. } => None,
        };
        let Some(rel) = rel else { continue };
        let exists = archivist_core::verify_no_symlink_components(repo_root, Path::new(rel))
            .is_ok_and(|resolved| resolved.exists());
        if !exists {
            diagnostics.push(
                archivist_core::Diagnostic::error(
                    "CODEMAP_MISSING_PATH",
                    format!("codemap path `{rel}` does not exist under the repository root"),
                )
                .with_location(&entry.doc_path, Some(entry.line)),
            );
        }
    }
    diagnostics
}

pub fn parse_code_target(raw: &str) -> Option<CodeTarget> {
    if raw.is_empty() || raw.contains(' ') {
        return None;
    }
    let normalized = raw.replace('\\', "/").trim_start_matches("./").to_owned();
    if let Some((path, symbol)) = normalized.split_once('#') {
        let symbol = symbol.trim();
        if symbol.is_empty() {
            return None;
        }
        return Some(CodeTarget::Symbol {
            path: (!path.is_empty()).then(|| path.to_owned()),
            symbol: symbol.to_owned(),
        });
    }
    if normalized.ends_with('/') {
        let folder = normalized.trim_end_matches('/').to_owned();
        return (!folder.is_empty()).then_some(CodeTarget::Folder { path: folder });
    }
    if !is_glob_or_schema_id(&normalized)
        && Path::new(&normalized)
            .extension()
            .is_some_and(|ext| !ext.is_empty())
    {
        return Some(CodeTarget::File { path: normalized });
    }
    if normalized.contains("::") {
        let symbol = normalized.rsplit("::").next()?.to_owned();
        return (!symbol.is_empty()).then_some(CodeTarget::Symbol { path: None, symbol });
    }
    None
}

fn is_glob_or_schema_id(token: &str) -> bool {
    if token.contains('*') || token.contains('?') {
        return true;
    }
    !token.contains('/')
        && token
            .rsplit_once('.')
            .and_then(|(_, tail)| tail.strip_prefix('v'))
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

impl CodeTarget {
    pub fn display_token(&self) -> String {
        match self {
            Self::File { path } => path.clone(),
            Self::Folder { path } => format!("{path}/"),
            Self::Symbol {
                path: Some(p),
                symbol,
            } => format!("{p}#{symbol}"),
            Self::Symbol { path: None, symbol } => format!("#{symbol}"),
        }
    }
}

/// Rewrites a managed codemap block (`<!-- <prefix>:codemap:start/end -->`) in
/// `text`, inserting sorted target bullets and optionally pruning `stale` targets.
/// Returns `Some(updated)` only if the document changed.
pub fn rewrite_codemap_block(
    text: &str,
    marker_prefix: &str,
    targets: &[CodeTarget],
    stale: &[CodeTarget],
) -> Option<String> {
    let start_tag = format!("<!-- {marker_prefix}:codemap:start -->");
    let end_tag = format!("<!-- {marker_prefix}:codemap:end -->");
    let mut kept: Vec<&CodeTarget> = targets.iter().filter(|t| !stale.contains(t)).collect();
    kept.sort();
    kept.dedup();

    let mut body = String::new();
    for target in kept {
        body.push_str(&format!("- `{}`\n", target.display_token()));
    }

    if let Some(start_idx) = text.find(&start_tag) {
        let after_start = start_idx + start_tag.len();
        let rel_end = text[after_start..].find(&end_tag)?;
        let end_idx = after_start + rel_end;
        let mut out = String::with_capacity(text.len() + body.len());
        out.push_str(&text[..after_start]);
        out.push('\n');
        out.push_str(&body);
        out.push_str(&text[end_idx..]);
        return (out != text).then_some(out);
    }

    // Fallback: append a managed codemap section if not present.
    let mut out = text.to_owned();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("\n## Code map\n\n{start_tag}\n{body}{end_tag}\n"));
    (out != text).then_some(out)
}
