use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use archivist_core::config::Config;
use archivist_core::diagnostics::ArchivistError;
use archivist_core::ignore::IgnoreMatcher;
use archivist_core::markdown::{SectionChunk, parse_markdown};
use archivist_core::pathutil::{clean_path, normalize_rel_path};
use archivist_core::scan::scan_docs_tree;
use serde::{Deserialize, Serialize};

const INDEX_VERSION: u32 = 2;
pub const MAX_DOC_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedDocument {
    pub path: String,
    pub title: String,
    pub size: u64,
    pub mtime_secs: u64,
    pub content_sha256: String,
    pub chunks: Vec<SectionChunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchIndex {
    pub version: u32,
    pub documents: BTreeMap<String, IndexedDocument>,
}

impl Default for SearchIndex {
    fn default() -> Self {
        Self {
            version: INDEX_VERSION,
            documents: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshStats {
    pub documents: usize,
    pub sections: usize,
    pub reindexed: usize,
    pub removed: usize,
}

impl SearchIndex {
    pub fn load(state_root: &Path) -> Self {
        match archivist_core::state::load_json::<Self>(state_root, "cache/search-index.json") {
            Ok(Some(index)) if index.version == INDEX_VERSION => index,
            _ => Self::default(),
        }
    }

    pub fn save(&self, state_root: &Path) -> Result<(), ArchivistError> {
        archivist_core::state::save_json(state_root, "cache/search-index.json", self)
    }

    /// Incrementally refreshes indexed Markdown documents under `config.docs_root`
    /// by checking the content digest and re-parsing only changed/added files.
    pub fn refresh(
        &mut self,
        repo_root: &Path,
        config: &Config,
        ignore: &IgnoreMatcher,
    ) -> Result<RefreshStats, ArchivistError> {
        let repo_root = clean_path(&std::path::absolute(repo_root)?);
        let tree = scan_docs_tree(&repo_root, config, ignore)?;
        let mut seen = BTreeSet::new();
        let mut reindexed = 0usize;

        for folder in tree.folders.values() {
            let candidates = folder
                .direct_files
                .iter()
                .chain(folder.stub_files.iter())
                .chain(folder.index_path.is_file().then_some(&folder.index_path));

            for abs_path in candidates {
                let meta = fs::metadata(abs_path)?;
                if !meta.is_file() || meta.len() > MAX_DOC_BYTES {
                    continue;
                }
                let rel = abs_path.strip_prefix(&repo_root).unwrap_or(abs_path);
                let rel_str = normalize_rel_path(rel);
                seen.insert(rel_str.clone());

                let size = meta.len();
                let mtime_secs = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);

                let text = read_document(abs_path)?;
                let content_sha256 = archivist_core::sha256_hex(&text);
                if let Some(existing) = self.documents.get(&rel_str)
                    && existing.content_sha256 == content_sha256
                {
                    continue;
                }
                let stem = abs_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("document");
                let parsed = parse_markdown(&text, stem);
                self.documents.insert(
                    rel_str.clone(),
                    IndexedDocument {
                        path: rel_str,
                        title: parsed.title,
                        content_sha256,
                        size,
                        mtime_secs,
                        chunks: parsed.chunks,
                    },
                );
                reindexed += 1;
            }
        }

        let before = self.documents.len();
        self.documents.retain(|path, _| seen.contains(path));
        let removed = before.saturating_sub(self.documents.len());
        let sections = self.documents.values().map(|d| d.chunks.len()).sum();

        Ok(RefreshStats {
            documents: self.documents.len(),
            sections,
            reindexed,
            removed,
        })
    }
}

pub(crate) fn read_document(path: &Path) -> Result<String, ArchivistError> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_DOC_BYTES {
        return Err(ArchivistError::InvalidConfig(format!(
            "expected a regular file of at most {MAX_DOC_BYTES} bytes: {}",
            path.display()
        )));
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(MAX_DOC_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_DOC_BYTES {
        return Err(ArchivistError::InvalidConfig(format!(
            "file exceeds {MAX_DOC_BYTES} bytes"
        )));
    }
    Ok(text)
}
