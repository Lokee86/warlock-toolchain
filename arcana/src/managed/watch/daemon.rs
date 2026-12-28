use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode};
use notify::{EventKind, RecursiveMode, Watcher};

use crate::managed::{Arcana, ArcanaError, IgnorePolicy, ScanOutcome, ScanReport};

use super::event::{ignored, is_ignore_file, relevant};
use super::{WatchNotice, WatchOptions, WatchSource, WatchStop};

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

        let mut policy = IgnorePolicy::load(self.repository())?;
        if stop.is_stopped() {
            return Ok(());
        }
        let startup = scan(None);
        if stop.is_stopped() {
            return Ok(());
        }
        notice(WatchNotice::Scan {
            source: WatchSource::Startup,
            report: startup?,
        });

        let mut pending = BTreeSet::<PathBuf>::new();
        let mut debounce_at = None::<Instant>;
        let mut reconcile_at = Instant::now() + options.reconcile;

        while !stop.is_stopped() {
            let timeout = wait_duration(debounce_at, reconcile_at);
            match receiver.recv_timeout(timeout) {
                Ok(Ok(event)) => {
                    if self.collect_paths(&mut policy, &event, &mut pending)? {
                        debounce_at = Some(Instant::now() + options.debounce);
                    }
                }
                Ok(Err(error)) => {
                    notice(WatchNotice::WatcherError {
                        error: error.to_string(),
                    });
                    scan_and_notify(&mut scan, None, WatchSource::Reconcile, &mut notice);
                    reconcile_at = Instant::now() + options.reconcile;
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }

            let now = Instant::now();
            if debounce_at.is_some_and(|deadline| now >= deadline) {
                debounce_at = None;
                // Only an enqueued path starts the debounce timer.
                let paths = std::mem::take(&mut pending).into_iter().collect::<Vec<_>>();
                scan_and_notify(&mut scan, Some(&paths), WatchSource::Watch, &mut notice);
            }
            if now >= reconcile_at {
                scan_and_notify(&mut scan, None, WatchSource::Reconcile, &mut notice);
                reconcile_at = now + options.reconcile;
            }
        }
        Ok(())
    }

    fn collect_paths(
        &self,
        policy: &mut IgnorePolicy,
        event: &notify::Event,
        pending: &mut BTreeSet<PathBuf>,
    ) -> Result<bool, ArcanaError> {
        // Reading the ignore policy can itself emit an open event on Linux.
        if matches!(
            event.kind,
            EventKind::Access(
                AccessKind::Open(_) | AccessKind::Read | AccessKind::Close(AccessMode::Read)
            )
        ) {
            return Ok(false);
        }
        let mut changed = false;
        for path in &event.paths {
            if is_ignore_file(self.repository(), path) {
                // Include this file and sibling events so the scan rediscovers scope.
                *policy = IgnorePolicy::load(self.repository())?;
            } else if ignored(policy, path) || !relevant(event, path) {
                continue;
            }
            pending.insert(path.clone());
            // A second event for an already pending path also resets the debounce.
            changed = true;
        }
        Ok(changed)
    }
}

fn scan_and_notify(
    scan: &mut impl FnMut(Option<&[PathBuf]>) -> Result<ScanReport, ArcanaError>,
    paths: Option<&[PathBuf]>,
    source: WatchSource,
    notice: &mut impl FnMut(WatchNotice),
) {
    match scan(paths) {
        Ok(report) => notice(WatchNotice::Scan { source, report }),
        Err(error) => notice(WatchNotice::ScanError {
            source,
            error: error.to_string(),
        }),
    }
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
