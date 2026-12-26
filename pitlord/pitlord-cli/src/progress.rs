//! Interactive stderr progress indicator: a braille spinner on a background
//! thread. Disabled for `--json` output, non-TTY stderr, and
//! `WARLOCK_NO_PROGRESS`, so piped and machine-readable output stays clean.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const ASCII_FRAMES: [&str; 4] = ["|", "/", "-", "\\"];
const TICK: Duration = Duration::from_millis(100);

/// Interactive progress is enabled only on a TTY without `--json` or the
/// `WARLOCK_NO_PROGRESS` opt-out.
pub fn should_enable(json_mode: bool) -> bool {
    !json_mode && !no_progress_env() && std::io::stderr().is_terminal()
}

fn no_progress_env() -> bool {
    no_progress_opt_out(std::env::var("WARLOCK_NO_PROGRESS").ok().as_deref())
}

fn no_progress_opt_out(value: Option<&str>) -> bool {
    matches!(value, Some(value) if !value.is_empty() && value != "0")
}

fn frames() -> &'static [&'static str] {
    if std::env::var("TERM").as_deref() == Ok("dumb") {
        &ASCII_FRAMES
    } else {
        &FRAMES
    }
}

pub struct ProgressIndicator {
    stop: Arc<AtomicBool>,
    label: Arc<Mutex<String>>,
    err_lock: Arc<Mutex<()>>,
    handle: Option<JoinHandle<()>>,
    enabled: bool,
    started: Instant,
}

impl ProgressIndicator {
    /// Starts a spinner labelled `label`. When `enabled` is false nothing is
    /// written and no thread is spawned.
    pub fn start(label: impl Into<String>, enabled: bool) -> Self {
        let mut indicator = Self {
            stop: Arc::new(AtomicBool::new(false)),
            label: Arc::new(Mutex::new(label.into())),
            err_lock: Arc::new(Mutex::new(())),
            handle: None,
            enabled,
            started: Instant::now(),
        };
        if enabled {
            let stop = indicator.stop.clone();
            let label = indicator.label.clone();
            let err_lock = indicator.err_lock.clone();
            let started = indicator.started;
            indicator.handle = Some(std::thread::spawn(move || {
                let frames = frames();
                let mut frame = 0usize;
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(TICK);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let text = label.lock().map(|l| l.clone()).unwrap_or_default();
                    let line = format!(
                        "\r\x1b[2K{} {text} ({:.1}s)",
                        frames[frame % frames.len()],
                        started.elapsed().as_secs_f32()
                    );
                    let _guard = err_lock.lock().ok();
                    let mut err = std::io::stderr();
                    let _ = err.write_all(line.as_bytes());
                    let _ = err.flush();
                    frame = frame.wrapping_add(1);
                }
            }));
        }
        indicator
    }

    /// Updates the spinner label.
    #[allow(dead_code)]
    pub fn set_message(&self, label: impl Into<String>) {
        if let Ok(mut current) = self.label.lock() {
            *current = label.into();
        }
    }

    /// Prints a one-shot step result line under the shared stderr lock so it
    /// never interleaves with the spinner. No-op when inactive.
    #[allow(dead_code)]
    pub fn finish_step(&self, label: &str, ok: bool, elapsed: Duration) {
        if !self.enabled {
            return;
        }
        let _guard = self.err_lock.lock().ok();
        let mut err = std::io::stderr();
        let mark = if ok { "✓" } else { "✗" };
        let _ = err.write_all(b"\r\x1b[2K");
        let _ = writeln!(err, "  {mark} {label} ({:.1}s)", elapsed.as_secs_f32());
        let _ = err.flush();
    }

    /// Stops the spinner and clears its line. Idempotent.
    pub fn finish(mut self) {
        self.stop_thread();
    }

    fn stop_thread(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if self.enabled {
            let _guard = self.err_lock.lock().ok();
            let mut err = std::io::stderr();
            let _ = err.write_all(b"\r\x1b[2K");
            let _ = err.flush();
        }
    }
}

impl Drop for ProgressIndicator {
    fn drop(&mut self) {
        self.stop_thread();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_indicator_spawns_no_thread_and_stays_silent() {
        let progress = ProgressIndicator::start("working…", false);
        assert!(progress.handle.is_none());
        progress.set_message("still working…");
        progress.finish_step("step", true, Duration::from_millis(5));
        progress.finish_step("step", false, Duration::from_millis(7));
        progress.finish();
    }

    #[test]
    fn json_mode_always_disables_progress() {
        assert!(!should_enable(true));
    }

    #[test]
    fn no_progress_opt_out_parsing() {
        assert!(no_progress_opt_out(Some("1")));
        assert!(no_progress_opt_out(Some("yes")));
        assert!(!no_progress_opt_out(Some("0")));
        assert!(!no_progress_opt_out(Some("")));
        assert!(!no_progress_opt_out(None));
    }

    #[test]
    fn finish_and_drop_are_idempotent() {
        let mut progress = ProgressIndicator::start("done…", false);
        progress.stop_thread();
        progress.stop_thread();
        drop(progress);
        let progress = ProgressIndicator::start("done…", false);
        progress.finish();
    }
}
