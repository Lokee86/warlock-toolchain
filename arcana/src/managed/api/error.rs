use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcanaError(String, Option<Box<crate::managed::ScanReport>>);

impl ArcanaError {
    pub(super) fn after_publication(
        report: &crate::managed::ScanReport,
        error: impl fmt::Display,
    ) -> Self {
        Self(
            format!(
                "Arcana committed {} ({}) before failure: {error}",
                report.generation, report.snapshot_id
            ),
            Some(Box::new(report.clone())),
        )
    }

    pub fn publication(&self) -> Option<&crate::managed::ScanReport> {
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

impl From<crate::managed::ScanExecutionError> for ArcanaError {
    fn from(value: crate::managed::ScanExecutionError) -> Self {
        Self::new(value.to_string())
    }
}

impl From<crate::managed::RepositoryError> for ArcanaError {
    fn from(value: crate::managed::RepositoryError) -> Self {
        Self::new(value.to_string())
    }
}

impl From<crate::managed::StorageError> for ArcanaError {
    fn from(value: crate::managed::StorageError) -> Self {
        Self::new(value.to_string())
    }
}

impl From<std::io::Error> for ArcanaError {
    fn from(value: std::io::Error) -> Self {
        Self::new(value.to_string())
    }
}
