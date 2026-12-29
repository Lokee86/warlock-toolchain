use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{EventKind, RecursiveMode, Watcher};

use arcana_index::lexicon::IgnorePolicy;

use crate::managed::{
    api::{error::ArcanaError, handle::Arcana},
    report::{ScanOutcome, ScanReport},
};

use super::event::{ignored, is_ignore_file, rebase_paths, relevant};
use super::model::{WatchNotice, WatchOptions, WatchSource, WatchStop};

impl Arcana {
    pub fn watch(
        &self,
        options: WatchOptions,
        stop: &WatchStop,
        notice: impl FnMut(WatchNotice),
    ) -> Result<(), ArcanaError> {
        self.watch_with_scan(
            options,
            stop,
            |paths| match self.refresh_with_cancel(paths, None, None, &|| stop.is_stopped())? {
                ScanOutcome::Completed(report) => Ok(report),
                ScanOutcome::Cancelled { .. } => Err(ArcanaError::new("watch stopped")),
            },
            notice,
        )
    }

    /// Watches the repository while the host controls each scan and its follow-up actions.
    pub fn watch_with_scan(
        &self,
        options: WatchOptions,
        stop: &WatchStop,
        mut scan: impl FnMut(Option<&[PathBuf]>) -> Result<ScanReport, ArcanaError>,
        mut notice: impl FnMut(WatchNotice),
    ) -> Result<(), ArcanaError> {
        let options = normalized(options);
        let (sender, receiver) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = sender.send(event);
        })
        .map_err(watch_error)?;
        watcher
            .watch(self.repository(), RecursiveMode::Recursive)
            .map_err(watch_error)?;

        let canonical = self.repository().canonicalize()?;
        let mut policy = IgnorePolicy::load(self.repository())?;
        scan_on_startup(stop, &mut scan, &mut notice)?;

        let mut pending = BTreeSet::<PathBuf>::new();
        let mut debounce_at = None::<Instant>;
        let mut reconcile_at = Instant::now() + options.reconcile;

        while !stop.is_stopped() {
            let timeout = wait_duration(debounce_at, reconcile_at);
            match receiver.recv_timeout(timeout) {
                Ok(Ok(mut event)) => {
                    rebase_paths(&mut event, &canonical, self.repository());
                    if self.collect_paths(&policy, &event, &mut pending) {
                        debounce_at = Some(Instant::now() + options.debounce);
                    }
                }
                Ok(Err(error)) => {
                    notice(WatchNotice::WatcherError {
                        error: error.to_string(),
                    });
                    reconcile_at = Instant::now();
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }

            let now = Instant::now();
            if debounce_at.is_some_and(|deadline| now >= deadline) {
                debounce_at = None;
                self.scan_and_notify(&mut policy, &mut scan, Some(&mut pending), &mut notice);
            }
            if now >= reconcile_at && !stop.is_stopped() {
                self.scan_and_notify(&mut policy, &mut scan, None, &mut notice);
                reconcile_at = now + options.reconcile;
            }
        }
        Ok(())
    }

    fn collect_paths(
        &self,
        policy: &IgnorePolicy,
        event: &notify::Event,
        pending: &mut BTreeSet<PathBuf>,
    ) -> bool {
        // Reading the ignore policy can itself emit an open event on Linux.
        if matches!(
            event.kind,
            EventKind::Access(
                AccessKind::Open(_) | AccessKind::Read | AccessKind::Close(AccessMode::Read)
            )
        ) {
            return false;
        }
        let mut changed = false;
        for path in &event.paths {
            if !is_ignore_file(self.repository(), path)
                && (ignored(policy, path) || !relevant(event, path))
            {
                continue;
            }
            pending.insert(path.clone());
            // A second event for an already pending path also resets the debounce.
            changed = true;
        }
        changed
    }

    fn scan_and_notify(
        &self,
        policy: &mut IgnorePolicy,
        scan: &mut impl FnMut(Option<&[PathBuf]>) -> Result<ScanReport, ArcanaError>,
        pending: Option<&mut BTreeSet<PathBuf>>,
        notice: &mut impl FnMut(WatchNotice),
    ) {
        let source = if pending.is_some() {
            WatchSource::Watch
        } else {
            WatchSource::Reconcile
        };
        // Read the policy after debounce. Keep pending edits on a failed reload
        // so an editor's partial write cannot stop watch or lose same-stamp edits.
        if pending
            .as_ref()
            .is_none_or(|paths| paths.iter().any(|p| is_ignore_file(self.repository(), p)))
        {
            match IgnorePolicy::load(self.repository()) {
                Ok(next) => *policy = next,
                Err(error) => {
                    return notice(WatchNotice::ScanError {
                        source,
                        error: error.to_string(),
                    });
                }
            }
        }
        let paths = pending.map(|paths| std::mem::take(paths).into_iter().collect::<Vec<_>>());
        match scan(paths.as_deref()) {
            Ok(report) => notice(WatchNotice::Scan { source, report }),
            Err(error) => notice(WatchNotice::ScanError {
                source,
                error: error.to_string(),
            }),
        }
    }
}

fn scan_on_startup(
    stop: &WatchStop,
    scan: &mut impl FnMut(Option<&[PathBuf]>) -> Result<ScanReport, ArcanaError>,
    notice: &mut impl FnMut(WatchNotice),
) -> Result<(), ArcanaError> {
    if stop.is_stopped() {
        return Ok(());
    }
    // Stopping before commit is quiet. A committed pair still belongs
    // to the caller, including any post-publication delivery failure.
    let report = match scan(None) {
        Err(error) if stop.is_stopped() && error.publication().is_none() => return Ok(()),
        result => result?,
    };
    if stop.is_stopped() && report.mode == "existing" {
        return Ok(());
    }
    notice(WatchNotice::Scan {
        source: WatchSource::Startup,
        report,
    });
    Ok(())
}

fn normalized(options: WatchOptions) -> WatchOptions {
    WatchOptions {
        debounce: positive(options.debounce, Duration::from_millis(150)),
        reconcile: positive(options.reconcile, Duration::from_secs(30)),
    }
}

fn positive(value: Duration, fallback: Duration) -> Duration {
    if value.is_zero() { fallback } else { value }
}

fn wait_duration(debounce: Option<Instant>, reconcile: Instant) -> Duration {
    let now = Instant::now();
    let next = debounce.map_or(reconcile, |deadline| deadline.min(reconcile));
    next.saturating_duration_since(now)
        .min(Duration::from_millis(100))
}

fn watch_error(error: impl ToString) -> ArcanaError {
    ArcanaError::new(error.to_string())
}
