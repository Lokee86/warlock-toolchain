use std::fmt;

use arcana_index::{RepositoryError, ScanExecutionError, StorageError};

use crate::managed::report::ScanReport;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcanaError(String, Option<Box<ScanReport>>);

impl ArcanaError {
    pub(super) fn after_publication(report: &ScanReport, error: impl fmt::Display) -> Self {
        Self(
            format!(
                "Arcana committed {} ({}) before failure: {error}",
                report.generation, report.snapshot_id
            ),
            Some(Box::new(report.clone())),
        )
    }

    pub fn publication(&self) -> Option<&ScanReport> {
        self.1.as_deref()
    }

    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into(), None)
    }
}

impl fmt::Display for ArcanaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ArcanaError {}

impl From<ScanExecutionError> for ArcanaError {
    fn from(value: ScanExecutionError) -> Self {
        Self::new(value.to_string())
    }
}

impl From<RepositoryError> for ArcanaError {
    fn from(value: RepositoryError) -> Self {
        Self::new(value.to_string())
    }
}

impl From<StorageError> for ArcanaError {
    fn from(value: StorageError) -> Self {
        Self::new(value.to_string())
    }
}

impl From<std::io::Error> for ArcanaError {
    fn from(value: std::io::Error) -> Self {
        Self::new(value.to_string())
    }
}
