use std::io::Write;
use std::path::PathBuf;

use crate::managed::{
    consumer::runner::run_pinned,
    report::{ScanOutcome, ScanReport},
    scan::Completion,
};
use crate::publication::state::Pin;

use super::{error::ArcanaError, handle::Arcana};

impl Arcana {
    pub fn scan(&self) -> Result<ScanReport, ArcanaError> {
        self.refresh(None, None, None)
    }

    /// Cancellation never rolls back a committed pair. The live lease spans hook delivery.
    pub fn scan_with_cancel(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ScanOutcome, ArcanaError> {
        self.refresh_with_cancel(None, None, None, cancelled)
    }

    pub fn refresh_for_query(&self) -> Result<ScanReport, ArcanaError> {
        self.scan()
    }

    pub fn scan_with_consumer_output(
        &self,
        output: &mut dyn Write,
    ) -> Result<ScanReport, ArcanaError> {
        self.refresh(None, None, Some(output))
    }

    pub fn scan_paths(&self, paths: &[PathBuf]) -> Result<ScanReport, ArcanaError> {
        self.refresh(Some(paths), None, None)
    }

    pub fn scan_paths_with_consumer_output(
        &self,
        paths: &[PathBuf],
        output: &mut dyn Write,
    ) -> Result<ScanReport, ArcanaError> {
        self.refresh(Some(paths), None, Some(output))
    }

    pub fn rebuild(&self, languages: &[String]) -> Result<ScanReport, ArcanaError> {
        self.refresh(None, Some(languages), None)
    }

    pub fn rebuild_with_consumer_output(
        &self,
        languages: &[String],
        output: &mut dyn Write,
    ) -> Result<ScanReport, ArcanaError> {
        self.refresh(None, Some(languages), Some(output))
    }

    fn refresh(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: Option<&[String]>,
        output: Option<&mut dyn Write>,
    ) -> Result<ScanReport, ArcanaError> {
        match self.refresh_with_cancel(paths, rebuild, output, &|| false)? {
            ScanOutcome::Completed(report) => Ok(report),
            ScanOutcome::Cancelled { .. } => unreachable!("unconditional scan"),
        }
    }

    pub(crate) fn refresh_with_cancel(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: Option<&[String]>,
        output: Option<&mut dyn Write>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ScanOutcome, ArcanaError> {
        self.deliver_after_commit(paths, rebuild, cancelled, |pin| {
            if self.registered_consumers {
                run_pinned(&self.repository, pin, output, cancelled)?;
            }
            Ok(Vec::new())
        })
    }

    /// Hosts can replace automatic process dispatch with reviewed deliveries.
    /// The writer is already released and the exact committed pair stays pinned
    /// until the callback returns. Delivery diagnostics accompany the report.
    pub fn scan_with_delivery(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: Option<&[String]>,
        cancelled: &dyn Fn() -> bool,
        deliver: &mut dyn FnMut(&Pin) -> Vec<String>,
    ) -> Result<ScanOutcome, ArcanaError> {
        self.deliver_after_commit(paths, rebuild, cancelled, |pin| Ok(deliver(pin)))
    }

    fn deliver_after_commit(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: Option<&[String]>,
        cancelled: &dyn Fn() -> bool,
        deliver: impl FnOnce(&Pin) -> Result<Vec<String>, ArcanaError>,
    ) -> Result<ScanOutcome, ArcanaError> {
        if paths.is_some() && rebuild.is_some() {
            return Err(ArcanaError::new("select either a path scan or a rebuild"));
        }
        match self.engine.run(paths, rebuild, cancelled)? {
            Completion::Cancelled(recovered) => Ok(ScanOutcome::Cancelled { recovered }),
            Completion::Committed(mut report, pin) => {
                if report.mode != "existing" {
                    if cancelled() {
                        report.warnings.push("Cancellation arrived after publication; pending consumer deliveries require explicit retry.".into());
                    } else {
                        let diagnostics = deliver(&pin)
                            .map_err(|error| ArcanaError::after_publication(&report, error))?;
                        report.warnings.extend(diagnostics);
                    }
                }
                Ok(ScanOutcome::Completed(report))
            }
        }
    }
}
