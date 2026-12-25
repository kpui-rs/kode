// @author kongweiguang
#![deny(unsafe_code)]

//! Coalesced background workspace watcher with build-storm noise filtering and overflow recovery.

mod poll_backend;

pub use poll_backend::{MAX_WATCH_ENTRIES, PollingFsWatchBackend, RESCAN_INTERVAL};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{FsBatch, FsChangeDebouncer, FsChangeEvent, MAX_PENDING_EVENTS};

/// Quiet debounce window aligned with WP-C5 (`350ms`).
pub const WATCH_COALESCE_MS: u64 = 350;
/// Maximum continuous burst deferral before forced flush (`1200ms`).
pub const WATCH_MAX_DEFER_MS: u64 = 1200;
/// Backoff schedule applied when the underlying watch backend reports an error.
pub const WATCH_BACKOFF_MS: [u64; 3] = [500, 1500, 4000];

/// Reason a watcher escalated to a full asynchronous workspace rescan.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowReason {
    /// OS kernel directory notification buffer overflowed (e.g. `ERROR_NOTIFY_ENUM_DIR`).
    KernelBufferOverflow,
    /// In-memory debouncer retention cap was exceeded.
    EventCapExceeded,
    /// Underlying watch handle failed and required reattachment.
    BackendDisconnected,
}

/// Output delivered from `WorkspaceWatcher::drain_batch` on the UI frame boundary.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchBatchOutcome {
    /// Filtered, coalesced incremental filesystem notifications.
    Incremental(Vec<FsChangeEvent>),
    /// Full asynchronous rescan requested after overflow or handle reset.
    OverflowRescan { reason: OverflowReason },
}

/// Raw poll result produced by one `FsWatchBackend` implementation.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchPoll {
    /// Incremental events observed before timeout.
    Events(Vec<FsChangeEvent>),
    /// Kernel notification buffer overflowed.
    Overflow,
    /// No events arrived before timeout.
    Idle,
}

/// Platform-agnostic backend contract feeding `WorkspaceWatcher`.
pub trait FsWatchBackend: Send + 'static {
    /// Blocks up to `timeout` waiting for raw filesystem change notifications.
    fn poll_events(&mut self, timeout: Duration) -> Result<WatchPoll, String>;
}

/// Returns whether a workspace-relative path belongs to noisy build or VCS internals.
#[must_use]
pub fn should_ignore_watch_path(rel_path: &str) -> bool {
    let normalized = rel_path.trim().replace('\\', "/");
    let clean = normalized.trim_start_matches("./").trim_start_matches('/');
    if clean.is_empty() {
        return true;
    }
    if clean == ".git/index.lock"
        || clean.starts_with(".git/objects/")
        || clean == ".git/objects"
    {
        return true;
    }
    clean.split('/').any(|seg| {
        matches!(seg, "target" | "node_modules" | "dist")
    })
}

/// Filters noisy paths out of an event batch and returns the surviving real events.
#[must_use]
pub fn filter_watch_events(events: Vec<FsChangeEvent>) -> Vec<FsChangeEvent> {
    events
        .into_iter()
        .filter(|event| match event {
            FsChangeEvent::Created(p)
            | FsChangeEvent::Modified(p)
            | FsChangeEvent::Removed(p) => !should_ignore_watch_path(p),
            FsChangeEvent::Renamed { from, to } => {
                !should_ignore_watch_path(from) || !should_ignore_watch_path(to)
            }
        })
        .collect()
}

/// Background workspace watcher with `350ms` coalescing, `1200ms` max defer, and clean shutdown.
pub struct WorkspaceWatcher {
    receiver: Receiver<WatchBatchOutcome>,
    shutdown: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for WorkspaceWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspaceWatcher")
            .field("active", &self.join.is_some())
            .finish_non_exhaustive()
    }
}

impl WorkspaceWatcher {
    /// Spawns a background watcher thread wrapping `backend` with a wake callback.
    pub fn spawn<B: FsWatchBackend>(
        mut backend: B,
        on_ready: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&shutdown);
        let join = thread::Builder::new()
            .name("kode-fs-watcher".to_owned())
            .spawn(move || {
                run_watcher_loop(&mut backend, &sender, &stop_flag, &on_ready);
            })
            .map_err(|error| format!("watcher thread spawn failed: {error}"))?;
        Ok(Self {
            receiver,
            shutdown,
            join: Some(join),
        })
    }

    /// Non-blockingly drains the next ready coalesced batch or overflow rescan signal.
    pub fn drain_batch(&self) -> Option<WatchBatchOutcome> {
        self.receiver.try_recv().ok()
    }

    /// Non-blockingly drains all currently queued watcher outcomes in arrival order.
    pub fn drain_all(&self) -> Vec<WatchBatchOutcome> {
        let mut out = Vec::new();
        while let Ok(item) = self.receiver.try_recv() {
            out.push(item);
        }
        out
    }

    /// Signals the background thread to exit cleanly without blocking indefinitely.
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for WorkspaceWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_watcher_loop<B: FsWatchBackend>(
    backend: &mut B,
    sender: &Sender<WatchBatchOutcome>,
    shutdown: &AtomicBool,
    on_ready: &dyn Fn(),
) {
    let start = Instant::now();
    let mut debouncer = FsChangeDebouncer::new(Duration::from_millis(WATCH_COALESCE_MS))
        .with_max_latency(Duration::from_millis(WATCH_MAX_DEFER_MS))
        .with_event_cap(MAX_PENDING_EVENTS);
    let mut backoff_index = 0_usize;
    let poll_timeout = Duration::from_millis(50);

    while !shutdown.load(Ordering::Acquire) {
        match backend.poll_events(poll_timeout) {
            Ok(WatchPoll::Events(raw)) => {
                backoff_index = 0;
                let now = start.elapsed();
                for event in filter_watch_events(raw) {
                    debouncer.push(event, now);
                }
            }
            Ok(WatchPoll::Overflow) => {
                backoff_index = 0;
                let _ = sender.send(WatchBatchOutcome::OverflowRescan {
                    reason: OverflowReason::KernelBufferOverflow,
                });
                on_ready();
            }
            Ok(WatchPoll::Idle) => {
                backoff_index = 0;
            }
            Err(_) => {
                let delay_ms = WATCH_BACKOFF_MS[backoff_index.min(WATCH_BACKOFF_MS.len() - 1)];
                backoff_index = backoff_index.saturating_add(1);
                let _ = sender.send(WatchBatchOutcome::OverflowRescan {
                    reason: OverflowReason::BackendDisconnected,
                });
                on_ready();
                let deadline = Instant::now() + Duration::from_millis(delay_ms);
                while !shutdown.load(Ordering::Acquire) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(25));
                }
                continue;
            }
        }
        let now = start.elapsed();
        if let Some(batch) = debouncer.take_batch(now) {
            let outcome = match batch {
                FsBatch::Events(events) if !events.is_empty() => {
                    WatchBatchOutcome::Incremental(events)
                }
                FsBatch::OverflowFullRescan => WatchBatchOutcome::OverflowRescan {
                    reason: OverflowReason::EventCapExceeded,
                },
                _ => continue,
            };
            if sender.send(outcome).is_err() {
                break;
            }
            on_ready();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_filter_drops_git_objects_target_node_modules_and_dist() {
        let raw = vec![
            FsChangeEvent::Modified(".git/objects/ab/1234".to_string()),
            FsChangeEvent::Created(".git/index.lock".to_string()),
            FsChangeEvent::Modified("target/debug/kode.exe".to_string()),
            FsChangeEvent::Created("web/node_modules/pkg/index.js".to_string()),
            FsChangeEvent::Modified("dist/bundle.js".to_string()),
            FsChangeEvent::Modified("src/main.rs".to_string()),
        ];
        let kept = filter_watch_events(raw);
        assert_eq!(kept, vec![FsChangeEvent::Modified("src/main.rs".to_string())]);
    }

    #[test]
    fn debouncer_coalesces_1000_burst_events_and_filters_500_git_objects() {
        let mut debouncer = FsChangeDebouncer::new(Duration::from_millis(WATCH_COALESCE_MS))
            .with_max_latency(Duration::from_millis(WATCH_MAX_DEFER_MS))
            .with_event_cap(MAX_PENDING_EVENTS);
        let mut raw = Vec::with_capacity(1500);
        for i in 0..500 {
            raw.push(FsChangeEvent::Created(format!(".git/objects/aa/{i}")));
        }
        for i in 0..1000 {
            raw.push(FsChangeEvent::Modified(format!("src/file_{i}.rs")));
        }
        let filtered = filter_watch_events(raw);
        assert_eq!(filtered.len(), 1000);
        let mut batches = 0_usize;
        for (i, event) in filtered.into_iter().enumerate() {
            let now = Duration::from_millis(i as u64);
            debouncer.push(event, now);
            if debouncer.take_batch(now).is_some() {
                batches += 1;
            }
        }
        if debouncer
            .take_batch(Duration::from_millis(1000 + WATCH_COALESCE_MS))
            .is_some()
        {
            batches += 1;
        }
        assert!(batches <= 2, "expected <= 2 coalesced batches, got {batches}");
    }

    #[test]
    fn watcher_surfaces_overflow_rescan_and_shuts_down_cleanly() {
        struct OverflowOnce(bool);
        impl FsWatchBackend for OverflowOnce {
            fn poll_events(&mut self, timeout: Duration) -> Result<WatchPoll, String> {
                if !self.0 {
                    self.0 = true;
                    return Ok(WatchPoll::Overflow);
                }
                thread::sleep(timeout);
                Ok(WatchPoll::Idle)
            }
        }
        let woken = Arc::new(AtomicBool::new(false));
        let woken_flag = Arc::clone(&woken);
        let mut watcher = WorkspaceWatcher::spawn(OverflowOnce(false), move || {
            woken_flag.store(true, Ordering::Release);
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_overflow = false;
        while Instant::now() < deadline {
            if let Some(WatchBatchOutcome::OverflowRescan {
                reason: OverflowReason::KernelBufferOverflow,
            }) = watcher.drain_batch()
            {
                saw_overflow = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(saw_overflow);
        assert!(woken.load(Ordering::Acquire));
        watcher.stop();
    }
}
