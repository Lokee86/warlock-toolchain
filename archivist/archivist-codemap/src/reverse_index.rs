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
}
