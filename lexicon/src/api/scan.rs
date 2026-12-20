use std::io::Write;
use std::path::PathBuf;

use crate::{ScanOutcome, ScanReport, run_consumers};

use super::{Lexicon, LexiconError};

impl Lexicon {
    pub fn scan(&self) -> Result<ScanReport, LexiconError> {
        let report = self.engine.scan()?;
        self.notify_consumers(&report, None)?;
        Ok(report)
    }

    /// A cancellation after discovery or analysis reports any snapshot
    /// recovered at entry and skips consumer notification.
    /// Finalization and publication run to completion once started. The callback
    /// runs under the store lock and must not re-enter the scanner.
    pub fn scan_with_cancel(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ScanOutcome, LexiconError> {
        let outcome = self.engine.direct_scan_with_cancel(None, cancelled)?;
        if let ScanOutcome::Completed(report) = &outcome {
            self.notify_consumers(report, None)?;
        }
        Ok(outcome)
    }

    /// Synchronizes repository state before a semantic query. Unlike `scan`,
    /// registered consumers are notified only when a new snapshot was published
    /// so unchanged queries incur zero consumer subprocess overhead.
    pub fn refresh_for_query(&self) -> Result<ScanReport, LexiconError> {
        let report = self.engine.scan()?;
        if !report.changed.is_empty() || !report.languages.is_empty() {
            self.notify_consumers(&report, None)?;
        }
        Ok(report)
    }

    pub fn scan_with_consumer_output(
        &self,
        output: &mut dyn Write,
    ) -> Result<ScanReport, LexiconError> {
        let report = self.engine.scan()?;
        self.notify_consumers(&report, Some(output))?;
        Ok(report)
    }

    pub fn scan_paths(&self, paths: &[PathBuf]) -> Result<ScanReport, LexiconError> {
        let report = self.engine.scan_paths(paths)?;
        self.notify_consumers(&report, None)?;
        Ok(report)
    }

    pub fn scan_paths_with_consumer_output(
        &self,
        paths: &[PathBuf],
        output: &mut dyn Write,
    ) -> Result<ScanReport, LexiconError> {
        let report = self.engine.scan_paths(paths)?;
        self.notify_consumers(&report, Some(output))?;
        Ok(report)
    }

    pub fn rebuild(&self, languages: &[String]) -> Result<ScanReport, LexiconError> {
        let report = self.engine.rebuild(languages)?;
        self.notify_consumers(&report, None)?;
        Ok(report)
    }

    pub fn rebuild_with_consumer_output(
        &self,
        languages: &[String],
        output: &mut dyn Write,
    ) -> Result<ScanReport, LexiconError> {
        let report = self.engine.rebuild(languages)?;
        self.notify_consumers(&report, Some(output))?;
        Ok(report)
    }

    fn notify_consumers(
        &self,
        report: &ScanReport,
        output: Option<&mut dyn Write>,
    ) -> Result<(), LexiconError> {
        if !self.registered_consumers {
            return Ok(());
        }
        run_consumers(
            &self.repository,
            &self.state_root,
            &report.snapshot_id,
            output,
        )
    }
}
