use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::codemap::{CodeTarget, CodemapEntry};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReverseIndex {
    pub by_file: BTreeMap<String, BTreeSet<PathBuf>>,
    pub by_folder: BTreeMap<String, BTreeSet<PathBuf>>,
    pub by_symbol: BTreeMap<String, BTreeSet<PathBuf>>,
}

impl ReverseIndex {
    pub fn build(entries: &[CodemapEntry]) -> Self {
        let mut index = Self::default();
        for entry in entries {
            match &entry.target {
                CodeTarget::File { path } => {
                    index
                        .by_file
                        .entry(path.clone())
                        .or_default()
                        .insert(entry.doc_path.clone());
                }
                CodeTarget::Folder { path } => {
                    index
                        .by_folder
                        .entry(path.clone())
                        .or_default()
                        .insert(entry.doc_path.clone());
                }
                CodeTarget::Symbol { path, symbol } => {
                    index
                        .by_symbol
                        .entry(symbol.clone())
                        .or_default()
                        .insert(entry.doc_path.clone());
                    if let Some(file_path) = path {
                        index
                            .by_file
                            .entry(file_path.clone())
                            .or_default()
                            .insert(entry.doc_path.clone());
                    }
                }
            }
        }
        index
    }

    pub fn docs_for_file(&self, path: &str) -> Vec<&PathBuf> {
        self.by_file
            .get(path)
            .map(|set| set.iter().collect())
            .unwrap_or_default()
    }

    pub fn docs_for_symbol(&self, symbol: &str) -> Vec<&PathBuf> {
        self.by_symbol
            .get(symbol)
            .map(|set| set.iter().collect())
            .unwrap_or_default()
    }

    /// Renders a deterministic Markdown reverse-index mapping code files,
    /// folders, and symbols back to the documentation files that describe them.
    pub fn render_markdown(&self, title: &str) -> String {
        let mut out = format!("# {title}\n\n");
        if !self.by_file.is_empty() {
            out.push_str("## Files\n\n");
            for (file, docs) in &self.by_file {
                let links = docs
                    .iter()
                    .map(|p| {
                        let s = p.to_string_lossy().replace('\\', "/");
                        format!("[{s}]({s})")
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!("- `{file}`: {links}\n"));
            }
            out.push('\n');
        }
        if !self.by_folder.is_empty() {
            out.push_str("## Folders\n\n");
            for (folder, docs) in &self.by_folder {
                let links = docs
                    .iter()
                    .map(|p| {
                        let s = p.to_string_lossy().replace('\\', "/");
                        format!("[{s}]({s})")
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!("- `{folder}/`: {links}\n"));
            }
            out.push('\n');
        }
        if !self.by_symbol.is_empty() {
            out.push_str("## Symbols\n\n");
            for (sym, docs) in &self.by_symbol {
                let links = docs
                    .iter()
                    .map(|p| {
                        let s = p.to_string_lossy().replace('\\', "/");
                        format!("[{s}]({s})")
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!("- `{sym}`: {links}\n"));
            }
            out.push('\n');
        }
        while out.ends_with("\n\n") {
            out.pop();
        }
        out
    }
}
