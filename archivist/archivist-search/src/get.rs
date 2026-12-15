use std::fs;
use std::path::Path;

use archivist_core::diagnostics::ArchivistError;
use archivist_core::pathutil::verify_no_symlink_components;
use serde::{Deserialize, Serialize};

use crate::index::MAX_DOC_BYTES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineSlice {
    pub path: String,
    pub from_line: usize,
    pub total_lines: usize,
    pub lines: Vec<String>,
}

/// Safely reads a bounded 1-based line slice from a repository file (refuses
/// symlinks, escapes outside `repo_root`, and files over `MAX_DOC_BYTES`).
pub fn read_lines(
    repo_root: &Path,
    rel_path: &Path,
    from_line: usize,
    count: usize,
) -> Result<LineSlice, ArchivistError> {
    let safe_path = verify_no_symlink_components(repo_root, rel_path)
        .map_err(|err| ArchivistError::UnsafePath(err.to_string()))?;
    let meta = fs::metadata(&safe_path)?;
    if meta.len() > MAX_DOC_BYTES {
        return Err(ArchivistError::InvalidConfig(format!(
            "file {} exceeds {} byte limit",
            rel_path.display(),
            MAX_DOC_BYTES
        )));
    }
    let content = fs::read_to_string(&safe_path)?;
    let all: Vec<&str> = content.lines().collect();
    let total_lines = all.len();
    let start_idx = from_line.saturating_sub(1).min(total_lines);
    let end_idx = start_idx.saturating_add(count).min(total_lines);
    let lines = all[start_idx..end_idx]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    Ok(LineSlice {
        path: rel_path.to_string_lossy().replace('\\', "/"),
        from_line: if start_idx < total_lines {
            start_idx + 1
        } else {
            total_lines
        },
        total_lines,
        lines,
    })
}
