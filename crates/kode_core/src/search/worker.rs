// @author kongweiguang

//! Single-generation streamed scanning and bounded batch delivery.

use std::mem::size_of;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use super::engine::SearchSource;
use super::scan::{FileSkip, scan_candidate};
use super::types::{
    CancelToken, SearchBatch, SearchGeneration, SearchHit, SearchModeNotice, SearchQuery,
    SearchTruncationReason,
};
use super::walk::{SearchFile, walk_files};

const SEARCH_HITS_PER_BATCH: usize = 32;

/// Shared scan permit pool that caps active generations across rapid restarts.
pub(super) struct WorkerLimiter {
    limit: usize,
    active: AtomicUsize,
}

impl WorkerLimiter {
    /// Creates a permit pool with at least one concurrent scanner.
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            active: AtomicUsize::new(0),
        }
    }

    /// Waits for a scan permit while polling cancellation at millisecond intervals.
    fn acquire(&self, cancel: &CancelToken) -> Option<WorkerPermit<'_>> {
        loop {
            if cancel.is_cancelled() {
                return None;
            }
            let active = self.active.load(Ordering::Acquire);
            if active < self.limit
                && self
                    .active
                    .compare_exchange(active, active + 1, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                if cancel.is_cancelled() {
                    self.active.fetch_sub(1, Ordering::AcqRel);
                    return None;
                }
                return Some(WorkerPermit { limiter: self });
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

struct WorkerPermit<'a> {
    limiter: &'a WorkerLimiter,
}

impl Drop for WorkerPermit<'_> {
    /// Returns the worker slot when one generation's scan loop exits.
    fn drop(&mut self) {
        self.limiter.active.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Worker lifecycle counters retained for deterministic shutdown verification.
#[derive(Default)]
pub(super) struct SearchMetrics {
    pub(super) workers_started: AtomicUsize,
    pub(super) workers_finished: AtomicUsize,
    pub(super) active_workers: AtomicUsize,
    pub(super) backpressure_events: AtomicUsize,
    /// Tracks spawned threads that have not yet returned from `run_generation`.
    ///
    /// Incremented before `thread::spawn` and decremented after the thread function
    /// returns, closing the race where a spawned thread has not yet entered its guard.
    pub(super) spawned_not_finished: AtomicUsize,
    /// Lock guarding the idle condition variable.
    pub(super) idle_lock: Mutex<()>,
    /// Notified when the last spawned worker returns.
    pub(super) idle_condvar: Condvar,
}

struct WorkerGuard {
    metrics: Arc<SearchMetrics>,
}

impl WorkerGuard {
    /// Records entry and guarantees a matching exit counter update.
    fn enter(metrics: Arc<SearchMetrics>) -> Self {
        metrics.workers_started.fetch_add(1, Ordering::Relaxed);
        metrics.active_workers.fetch_add(1, Ordering::AcqRel);
        Self { metrics }
    }
}

impl Drop for WorkerGuard {
    /// Records termination on normal return and unwind paths.
    fn drop(&mut self) {
        self.metrics.active_workers.fetch_sub(1, Ordering::AcqRel);
        self.metrics
            .workers_finished
            .fetch_add(1, Ordering::Relaxed);
    }
}

/// Arguments captured by one search coordinator.
pub(super) struct SearchRun {
    pub(super) source: Arc<dyn SearchSource>,
    pub(super) query: SearchQuery,
    pub(super) generation: SearchGeneration,
    pub(super) cancel: CancelToken,
    pub(super) retention_hits: usize,
    pub(super) retention_bytes: usize,
    pub(super) limiter: Arc<WorkerLimiter>,
    pub(super) sender: SyncSender<SearchBatch>,
    pub(super) metrics: Arc<SearchMetrics>,
}

/// Cumulative generation counters copied into every streamed batch.
#[derive(Default)]
struct GenerationStats {
    files_scanned: usize,
    hit_count: usize,
    retained_bytes: usize,
    files_skipped_binary: usize,
    files_skipped_invalid_utf8: usize,
    files_unreadable: usize,
    dirty_revisions_dropped: usize,
    truncation_reason: Option<SearchTruncationReason>,
    unreported_files: usize,
    mode_notices: Vec<SearchModeNotice>,
}

/// Traverses files on the coordinator thread while scanning concurrently across up to 4 workers.
pub(super) fn run_generation(run: SearchRun) {
    let Some(_permit) = run.limiter.acquire(&run.cancel) else {
        return;
    };
    let _guard = WorkerGuard::enter(Arc::clone(&run.metrics));
    let worker_count = thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
    let state = Mutex::new(GenerationContext {
        source: run.source.as_ref(),
        generation: run.generation,
        cancel: &run.cancel,
        retention_hits: run.retention_hits,
        retention_bytes: run.retention_bytes,
        sender: &run.sender,
        metrics: &run.metrics,
        stats: GenerationStats::default(),
        stopped: false,
    });
    let (work_tx, work_rx) = mpsc::sync_channel::<SearchFile>(128);
    let rx_shared = Mutex::new(work_rx);
    let walk_done = std::sync::atomic::AtomicBool::new(false);
    let source_ref = run.source.as_ref();
    let query_ref = &run.query;
    let cancel_ref = &run.cancel;
    let done_ref = &walk_done;
    let walk_errors = thread::scope(|scope| {
        for _ in 0..worker_count {
            let (rx_ref, state_ref) = (&rx_shared, &state);
            scope.spawn(move || {
                scanner_worker_loop(rx_ref, state_ref, source_ref, query_ref, cancel_ref, done_ref);
            });
        }
        let walk_stats = walk_files(source_ref, query_ref, cancel_ref, |file| {
            let mut pending = file;
            loop {
                let stopped = state.lock().map_or(true, |ctx| ctx.stopped);
                if stopped || cancel_ref.is_cancelled() {
                    return false;
                }
                match work_tx.try_send(pending) {
                    Ok(()) => return true,
                    Err(TrySendError::Full(returned)) => {
                        pending = returned;
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(TrySendError::Disconnected(_)) => return false,
                }
            }
        });
        done_ref.store(true, Ordering::Release);
        drop(work_tx);
        walk_stats.errors
    });
    if let Ok(mut context) = state.lock() {
        context.stats.files_unreadable = context
            .stats
            .files_unreadable
            .saturating_add(walk_errors);
        if !run.cancel.is_cancelled() {
            context.finish();
        }
    }
}

/// Drains bounded file candidates concurrently without holding locks across blocking I/O.
fn scanner_worker_loop(
    rx_shared: &Mutex<mpsc::Receiver<SearchFile>>,
    state: &Mutex<GenerationContext<'_>>,
    source: &dyn SearchSource,
    query: &SearchQuery,
    cancel: &CancelToken,
    walk_done: &std::sync::atomic::AtomicBool,
) {
    loop {
        if cancel.is_cancelled() {
            break;
        }
        let next = match rx_shared.lock() {
            Ok(rx) => match rx.try_recv() {
                Ok(file) => Some(file),
                Err(mpsc::TryRecvError::Empty) => {
                    if walk_done.load(Ordering::Acquire) {
                        break;
                    }
                    drop(rx);
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
            },
            Err(_) => break,
        };
        let Some(file) = next else {
            break;
        };
        let (rem_hits, rem_bytes, stopped) = match state.lock() {
            Ok(ctx) => (
                ctx.retention_hits.saturating_sub(ctx.stats.hit_count),
                ctx.retention_bytes.saturating_sub(ctx.stats.retained_bytes),
                ctx.stopped,
            ),
            Err(_) => break,
        };
        if stopped || cancel.is_cancelled() {
            break;
        }
        let scan = scan_candidate(source, &file, query, rem_hits, rem_bytes, cancel);
        let Ok(mut ctx) = state.lock() else {
            break;
        };
        if !ctx.commit_scan_result(&file, scan) {
            break;
        }
    }
}

struct GenerationContext<'a> {
    source: &'a dyn SearchSource,
    generation: SearchGeneration,
    cancel: &'a CancelToken,
    retention_hits: usize,
    retention_bytes: usize,
    sender: &'a SyncSender<SearchBatch>,
    metrics: &'a SearchMetrics,
    stats: GenerationStats,
    stopped: bool,
}

impl GenerationContext<'_> {
    /// Commits one completed parallel file scan result under the generation counter lock.
    fn commit_scan_result(&mut self, file: &SearchFile, scan: super::scan::FileScan) -> bool {
        if self.cancel.is_cancelled() || self.stopped {
            return false;
        }
        self.stats.files_scanned = self.stats.files_scanned.saturating_add(1);
        self.stats.unreported_files = self.stats.unreported_files.saturating_add(1);
        if let Some(revision) = scan.dirty_revision
            && !self.source.dirty_revision_is_current(&file.path, revision)
        {
            self.stats.dirty_revisions_dropped =
                self.stats.dirty_revisions_dropped.saturating_add(1);
            return self.flush_progress_if_due();
        }
        match scan.skip {
            Some(FileSkip::Binary) => {
                self.stats.files_skipped_binary = self.stats.files_skipped_binary.saturating_add(1);
            }
            Some(FileSkip::InvalidUtf8) => {
                self.stats.files_skipped_invalid_utf8 =
                    self.stats.files_skipped_invalid_utf8.saturating_add(1);
            }
            Some(FileSkip::Unreadable) => {
                self.stats.files_unreadable = self.stats.files_unreadable.saturating_add(1);
            }
            Some(FileSkip::Cancelled) => return false,
            None => {}
        }
        let stop_after_file = matches!(
            scan.truncation_reason,
            Some(SearchTruncationReason::HitLimit | SearchTruncationReason::ByteLimit)
        );
        if let Some(reason) = scan.truncation_reason
            && self.stats.truncation_reason.is_none()
        {
            self.stats.truncation_reason = Some(reason);
        }
        // Collect explicit mode notices before publishing hits.
        self.stats.mode_notices.extend(scan.mode_notices);
        if !scan.hits.is_empty() && !self.send_file_hits(scan.hits, scan.dirty_revision, &file.path)
        {
            return false;
        }
        if stop_after_file {
            self.stopped = true;
            return false;
        }
        self.flush_progress_if_due()
    }

    /// Sends progress after several files produced no hit batch.
    fn flush_progress_if_due(&mut self) -> bool {
        if self.stats.unreported_files < 8 {
            return true;
        }
        let files_scanned = std::mem::take(&mut self.stats.unreported_files);
        let batch = self.batch(Vec::new(), files_scanned, false);
        self.send_batch(batch, None) == SendResult::Sent
    }

    /// Publishes a file's hits in small batches and commits only successfully sent counters.
    fn send_file_hits(
        &mut self,
        hits: Vec<SearchHit>,
        dirty_revision: Option<u64>,
        path: &str,
    ) -> bool {
        let mut pending = hits.into_iter().peekable();
        while pending.peek().is_some() {
            if self.cancel.is_cancelled() {
                return false;
            }
            let mut chunk = Vec::with_capacity(SEARCH_HITS_PER_BATCH);
            let mut chunk_bytes = 0_usize;
            for _ in 0..SEARCH_HITS_PER_BATCH {
                let Some(hit) = pending.next() else {
                    break;
                };
                chunk_bytes = chunk_bytes
                    .saturating_add(size_of::<SearchHit>())
                    .saturating_add(hit.path.len())
                    .saturating_add(hit.matched_text.len());
                chunk.push(hit);
            }
            let next_hit_count = self.stats.hit_count.saturating_add(chunk.len());
            let next_bytes = self.stats.retained_bytes.saturating_add(chunk_bytes);
            let files_scanned = std::mem::take(&mut self.stats.unreported_files);
            let batch =
                self.batch_with_totals(chunk, files_scanned, false, next_hit_count, next_bytes);
            match self.send_batch(batch, dirty_revision.map(|revision| (path, revision))) {
                SendResult::Sent => {
                    self.stats.hit_count = next_hit_count;
                    self.stats.retained_bytes = next_bytes;
                }
                SendResult::Stale => {
                    self.stats.dirty_revisions_dropped =
                        self.stats.dirty_revisions_dropped.saturating_add(1);
                    return true;
                }
                SendResult::Cancelled | SendResult::Disconnected => return false,
            }
        }
        true
    }

    /// Sends one completion batch carrying the generation-wide retained and skip counters.
    fn finish(&mut self) {
        let batch = self.batch(Vec::new(), self.stats.files_scanned, true);
        let _ = self.send_batch(batch, None);
    }

    /// Builds a batch from the current cumulative counters.
    fn batch(&self, hits: Vec<SearchHit>, files_scanned: usize, complete: bool) -> SearchBatch {
        self.batch_with_totals(
            hits,
            files_scanned,
            complete,
            self.stats.hit_count,
            self.stats.retained_bytes,
        )
    }

    /// Builds a batch with the totals that become visible if its hit payload is accepted.
    fn batch_with_totals(
        &self,
        hits: Vec<SearchHit>,
        files_scanned: usize,
        complete: bool,
        hit_count: usize,
        retained_bytes: usize,
    ) -> SearchBatch {
        SearchBatch {
            generation: self.generation,
            hits,
            files_scanned,
            complete,
            truncated: self.stats.truncation_reason.is_some(),
            truncation_reason: self.stats.truncation_reason,
            retained_bytes,
            hit_count,
            files_skipped_binary: self.stats.files_skipped_binary,
            files_skipped_invalid_utf8: self.stats.files_skipped_invalid_utf8,
            files_unreadable: self.stats.files_unreadable,
            dirty_revisions_dropped: self.stats.dirty_revisions_dropped,
            mode_notices: self.stats.mode_notices.clone(),
        }
    }

    /// Retries one bounded-channel send while checking cancellation and dirty revision freshness.
    fn send_batch(&self, batch: SearchBatch, dirty_revision: Option<(&str, u64)>) -> SendResult {
        let mut pending = Some(batch);
        loop {
            if self.cancel.is_cancelled() {
                return SendResult::Cancelled;
            }
            let mut attempt = None;
            let mut publish = || {
                if let Some(batch) = pending.take() {
                    attempt = Some(self.sender.try_send(batch));
                }
            };
            let revision_current = if let Some((path, revision)) = dirty_revision {
                self.source
                    .publish_if_dirty_revision_current(path, revision, &mut publish)
            } else {
                publish();
                true
            };
            if !revision_current {
                return SendResult::Stale;
            }
            match attempt {
                Some(Ok(())) => return SendResult::Sent,
                Some(Err(TrySendError::Disconnected(_))) => return SendResult::Disconnected,
                Some(Err(TrySendError::Full(batch))) => {
                    self.metrics
                        .backpressure_events
                        .fetch_add(1, Ordering::Relaxed);
                    pending = Some(batch);
                    thread::sleep(Duration::from_millis(1));
                }
                None => return SendResult::Stale,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SendResult {
    Sent,
    Stale,
    Cancelled,
    Disconnected,
}
