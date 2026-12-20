use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::diagnostics::Diagnostic;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderInfo {
    pub path: PathBuf,
    pub index_path: PathBuf,
    pub direct_files: Vec<PathBuf>,
    pub stub_files: Vec<PathBuf>,
    pub subfolders: Vec<PathBuf>,
    pub is_stubs: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocsTree {
    pub root: PathBuf,
    pub folders: BTreeMap<PathBuf, FolderInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexEntry {
    pub index_path: PathBuf,
    pub section: String,
    pub link_text: String,
    pub link_target: String,
    pub description: String,
    pub original_line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileUpdate {
    pub path: PathBuf,
    pub old_text: Option<String>,
    pub new_text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileResult {
    pub updates: Vec<FileUpdate>,
    pub messages: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}
