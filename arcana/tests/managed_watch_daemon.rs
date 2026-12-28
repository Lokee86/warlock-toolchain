#[path = "../index/tests/support/mod.rs"]
mod support;

use std::sync::Arc;
use std::time::Duration;

use arcana::managed::{Arcana, WatchNotice, WatchOptions, WatchSource, WatchStop};
use arcana_index::AdapterHost;

use support::TestDirectory;
use support::scan_adapter::{FixtureAdapter, write};

#[test]
fn watch_performs_startup_scan_and_honors_stop_token() {
    let root = TestDirectory::new("watch-startup");
    let repository = root.path.join("repository");
    let adapter_root = root.path.join("adapters");
    write(&repository, "a.py", "value = 1\n");
    write(&adapter_root, "python/adapter.py", "version = 1\n");

    let adapter = Arc::new(FixtureAdapter::new(false));
    let mut host = AdapterHost::new(&adapter_root);
    host.register("python", adapter);
    let (lexicon, initialized) = Arcana::initialize_with_host(&repository, host).unwrap();

    let stop = WatchStop::default();
    let signal = stop.clone();
    let mut notices = Vec::new();
    lexicon
        .watch(
            WatchOptions {
                debounce: Duration::from_millis(10),
                reconcile: Duration::from_millis(50),
            },
            &stop,
            |notice| {
                notices.push(notice);
                signal.stop();
            },
        )
        .unwrap();

    assert!(stop.is_stopped());
    assert_eq!(notices.len(), 1);
    match &notices[0] {
        WatchNotice::Scan { source, report } => {
            assert_eq!(*source, WatchSource::Startup);
            assert_eq!(report.snapshot_id, initialized.snapshot_id);
            assert!(report.changed.is_empty());
        }
        other => panic!("unexpected notice: {other:?}"),
    }
}

#[test]
fn competing_init_scan_and_watch_cannot_publish_over_an_active_writer() {
    let root = TestDirectory::new("watch-contended");
    let repo = root.path.join("repository");
    let adapters = root.path.join("adapters");
    write(&repo, "a.py", "value = 1\n");
    write(&adapters, "python/adapter.py", "version = 1\n");
    let host = || {
        let mut host = AdapterHost::new(&adapters);
        host.register("python", Arc::new(FixtureAdapter::new(false)));
        host
    };
    let (handle, first) = Arcana::initialize_with_host(&repo, host()).unwrap();
    let state = handle.state_root();
    let config = std::fs::read(state.join("config.json")).unwrap();
    write(&repo, "a.py", "value = 2\n");
    let raced = std::cell::Cell::new(false);
    // The cancellation callback runs at the final check under the writer lock.
    // Compete after install, while the old generation is still CURRENT.
    let result = handle
        .scan_with_cancel(&|| {
            if !state.join("PENDING").exists() || raced.replace(true) {
                return false;
            }
            let busy = |err: arcana::managed::ArcanaError| {
                assert!(err.to_string().contains("already being updated"), "{err}");
            };
            let Err(err) = Arcana::initialize_with_host(&repo, host()) else {
                panic!("competing init succeeded")
            };
            busy(err);
            busy(handle.scan().unwrap_err());
            busy(
                handle
                    .watch(WatchOptions::default(), &WatchStop::default(), |_| {
                        panic!("watch published during an active transaction");
                    })
                    .unwrap_err(),
            );
            assert_eq!(handle.store().current().unwrap().0, first.snapshot_id);
            assert_eq!(std::fs::read(state.join("config.json")).unwrap(), config);
            assert!(state.join("PENDING").is_file());
            false
        })
        .unwrap();
    assert!(raced.get());
    let arcana::managed::ScanOutcome::Completed(next) = result else {
        panic!("primary writer was cancelled");
    };
    assert_ne!(next.snapshot_id, first.snapshot_id);
    assert_eq!(handle.store().current().unwrap().0, next.snapshot_id);
    assert!(!state.join("PENDING").exists());
    assert_eq!(handle.scan().unwrap().generation, next.generation);
}

#[test]
fn watch_recovers_after_invalid_ignore_file_without_losing_edits() {
    let root = TestDirectory::new("watch-ignore-error");
    let repo = root.path.join("repository");
    let adapters = root.path.join("adapters");
    write(&repo, "a.py", "value = 1\n");
    write(&adapters, "python/adapter.py", "version = 1\n");
    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(FixtureAdapter::new(false)));
    let (arcana, first) = Arcana::initialize_with_host(&repo, host).unwrap();
    let repo = arcana.repository();
    let ignore = repo.join(".lexiconignore");
    let stop = WatchStop::default();
    let mut recovered = false;
    let mut failed = false;
    arcana
        .watch(
            WatchOptions {
                debounce: Duration::from_millis(100),
                reconcile: Duration::from_secs(10),
            },
            &stop,
            |notice| match notice {
                WatchNotice::Scan {
                    source: WatchSource::Startup,
                    ..
                } => {
                    let source = repo.join("a.py");
                    let stamp = std::fs::metadata(&source).unwrap().modified().unwrap();
                    std::fs::write(&ignore, [0xff]).unwrap();
                    write(repo, "a.py", "value = 2\n");
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open(source)
                        .unwrap()
                        .set_modified(stamp)
                        .unwrap();
                }
                WatchNotice::ScanError {
                    source: WatchSource::Watch,
                    ..
                } if !failed => {
                    assert_eq!(arcana.store().current().unwrap().0, first.snapshot_id);
                    failed = true;
                    std::fs::write(&ignore, "unrelated/\n").unwrap();
                }
                WatchNotice::Scan {
                    source: WatchSource::Watch,
                    report,
                } if failed => {
                    assert_ne!(report.snapshot_id, first.snapshot_id);
                    assert!(report.changed.iter().any(|change| change.new == "a.py"));
                    recovered = true;
                    stop.stop();
                }
                other => panic!("unexpected watch notice: {other:?}"),
            },
        )
        .unwrap();
    assert!(recovered);
}

#[test]
fn stopping_during_startup_preserves_the_committed_report() {
    let root = TestDirectory::new("watch-stop-report");
    let repo = root.path.join("repository");
    let adapters = root.path.join("adapters");
    write(&repo, "a.py", "value = 1\n");
    write(&adapters, "python/adapter.py", "version = 1\n");
    let mut host = AdapterHost::new(&adapters);
    host.register("python", Arc::new(FixtureAdapter::new(false)));
    let (arcana, first) = Arcana::initialize_with_host(&repo, host).unwrap();
    write(&repo, "a.py", "value = 22\n");
    let stop = WatchStop::default();
    let mut reported = None;
    arcana
        .watch_with_scan(
            WatchOptions::default(),
            &stop,
            |_| {
                let report = arcana.scan()?;
                stop.stop();
                Ok(report)
            },
            |notice| match notice {
                WatchNotice::Scan {
                    source: WatchSource::Startup,
                    report,
                } => reported = Some(report),
                other => panic!("unexpected notice: {other:?}"),
            },
        )
        .unwrap();
    let report = reported.unwrap();
    assert_ne!(report.generation, first.generation);
    assert_eq!(arcana.store().current().unwrap().0, report.snapshot_id);
}
