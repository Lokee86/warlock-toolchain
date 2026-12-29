use arcana_index::Change;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    pub changed: Vec<Change>,
    pub languages: Vec<String>,
    pub snapshot_id: String,
    pub generation: String,
    pub mode: String,
    pub warnings: Vec<String>,
    pub fallback: Option<String>,
    pub cleanup_pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanOutcome {
    Completed(ScanReport),
    Cancelled { recovered: Option<String> },
}
