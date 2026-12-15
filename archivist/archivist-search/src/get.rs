use std::path::Path;

use archivist_core::diagnostics::ArchivistError;
use archivist_core::pathutil::verify_no_symlink_components;
use serde::{Deserialize, Serialize};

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
    if from_line == 0 {
        return Err(ArchivistError::InvalidConfig(
            "line numbers start at 1".into(),
        ));
    }
    let content = crate::index::read_document(&safe_path)?;
    let total_lines = content.lines().count();
    let lines = content
        .lines()
        .skip(from_line - 1)
        .take(count)
        .map(str::to_owned)
        .collect();
    Ok(LineSlice {
        path: rel_path.to_string_lossy().replace('\\', "/"),
        from_line,
        total_lines,
        lines,
    })
}
