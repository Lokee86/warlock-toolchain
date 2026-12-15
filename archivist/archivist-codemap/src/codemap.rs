use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use archivist_core::config::CodemapConfig;
use archivist_core::markdown::parse_markdown;
use regex::Regex;
use serde::{Deserialize, Serialize};

static BACKTICK_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`([^`\r\n]+)`").unwrap());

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
    File { path: String },
    Folder { path: String },
    Symbol { path: Option<String>, symbol: String },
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
    for chunk in parsed.chunks {
        let leaf_heading = chunk
            .heading_path
            .rsplit(" > ")
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !headings.iter().any(|h| h == &leaf_heading) {
            continue;
        }
        for (offset, line) in chunk.body.lines().enumerate() {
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
    if normalized.contains('/') && normalized.contains('.') {
        return Some(CodeTarget::File { path: normalized });
    }
    if normalized.contains("::") {
        let symbol = normalized.rsplit("::").next()?.to_owned();
        return (!symbol.is_empty()).then_some(CodeTarget::Symbol {
            path: None,
            symbol,
        });
    }
    None
}
