// @author kongweiguang

//! Scoped file workers and cancellation-aware bounded batch delivery.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::thread;
use std::time::Duration;

use super::engine::SearchSource;
use super::types::{CancelToken, SearchBatch, SearchGeneration, SearchHit, SearchQuery};
use super::walk::SearchFile;

const SEARCH_HITS_PER_BATCH: usize = 32;
const MAX_RESULTS_PER_FILE: usize = 10_000;

/// Shared scan permit pool that caps workers across overlapping generations.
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
    pub(super) worker_count: usize,
    pub(super) limiter: Arc<WorkerLimiter>,
    pub(super) sender: SyncSender<SearchBatch>,
    pub(super) metrics: Arc<SearchMetrics>,
}

/// Traverses files, scans them on bounded scoped workers, and streams completion.
pub(super) fn run_generation(run: SearchRun) {
    let Some(traversal_permit) = run.limiter.acquire(&run.cancel) else {
        return;
    };
    let files = Arc::new(super::walk::collect_files(
        &run.source,
        &run.query,
        &run.cancel,
    ));
    drop(traversal_permit);
    let next_file = AtomicUsize::new(0);
    let files_scanned = AtomicUsize::new(0);
    if !run.cancel.is_cancelled() {
        thread::scope(|scope| {
            for _ in 0..run.worker_count {
                let source = Arc::clone(&run.source);
                let files = Arc::clone(&files);
                let query = run.query.clone();
                let cancel = run.cancel.clone();
                let sender = run.sender.clone();
                let metrics = Arc::clone(&run.metrics);
                let limiter = Arc::clone(&run.limiter);
                let next_file = &next_file;
                let files_scanned = &files_scanned;
                scope.spawn(move || {
                    let Some(_permit) = limiter.acquire(&cancel) else {
                        return;
                    };
                    let _guard = WorkerGuard::enter(Arc::clone(&metrics));
                    WorkerContext {
                        source: &*source,
                        files: &files,
                        next_file,
                        files_scanned,
                        query: &query,
                        generation: run.generation,
                        cancel: &cancel,
                        sender: &sender,
                        metrics: &metrics,
                    }
                    .run();
                });
            }
        });
    }
    if !run.cancel.is_cancelled() {
        let batch = SearchBatch {
            generation: run.generation,
            hits: Vec::new(),
            files_scanned: files_scanned.load(Ordering::Acquire),
            complete: true,
        };
        let _ = send_cancelable(&run.sender, batch, &run.cancel, &run.metrics);
    }
}

struct WorkerContext<'a> {
    source: &'a dyn SearchSource,
    files: &'a [SearchFile],
    next_file: &'a AtomicUsize,
    files_scanned: &'a AtomicUsize,
    query: &'a SearchQuery,
    generation: SearchGeneration,
    cancel: &'a CancelToken,
    sender: &'a SyncSender<SearchBatch>,
    metrics: &'a SearchMetrics,
}

impl WorkerContext<'_> {
    /// Claims and scans file indices until work or the generation is exhausted.
    fn run(&self) {
        let mut unreported_files = 0_usize;
        while !self.cancel.is_cancelled() {
            let index = self.next_file.fetch_add(1, Ordering::Relaxed);
            let Some(file) = self.files.get(index) else {
                break;
            };
            self.files_scanned.fetch_add(1, Ordering::Relaxed);
            unreported_files = unreported_files.saturating_add(1);
            if self.skip_file(file) {
                if !self.flush_if_due(&mut unreported_files) {
                    return;
                }
                continue;
            }
            let Ok(Some(bytes)) = self
                .source
                .read_file_bounded(&file.path, self.query.max_file_bytes)
            else {
                continue;
            };
            if bytes.contains(&0) {
                continue;
            }
            let hits = find_hits(&file.path, &bytes, self.query, self.cancel);
            if !self.send_hits(hits, &mut unreported_files) {
                return;
            }
            if !self.flush_if_due(&mut unreported_files) {
                return;
            }
        }
        if !self.cancel.is_cancelled() && unreported_files > 0 {
            self.flush_files(unreported_files);
        }
    }

    /// Returns whether query bounds exclude this file before reading its contents.
    fn skip_file(&self, file: &SearchFile) -> bool {
        file.len > self.query.max_file_bytes || self.query.max_results_per_file == 0
    }

    /// Sends an empty progress batch after eight files accumulated without a hit batch.
    fn flush_if_due(&self, unreported_files: &mut usize) -> bool {
        if *unreported_files < 8 {
            return true;
        }
        let count = std::mem::take(unreported_files);
        self.flush_files(count)
    }

    /// Sends one hit vector as chunks no larger than the public batch bound.
    fn send_hits(&self, hits: Vec<SearchHit>, unreported_files: &mut usize) -> bool {
        let mut chunk = Vec::with_capacity(SEARCH_HITS_PER_BATCH);
        let mut hit_iter = hits.into_iter().peekable();
        while let Some(hit) = hit_iter.next() {
            if self.cancel.is_cancelled() {
                return false;
            }
            chunk.push(hit);
            if chunk.len() == SEARCH_HITS_PER_BATCH || hit_iter.peek().is_none() {
                let batch = SearchBatch {
                    generation: self.generation,
                    hits: std::mem::take(&mut chunk),
                    files_scanned: std::mem::take(unreported_files),
                    complete: false,
                };
                if !send_cancelable(self.sender, batch, self.cancel, self.metrics) {
                    return false;
                }
            }
        }
        true
    }

    /// Sends one bounded file-progress batch.
    fn flush_files(&self, count: usize) -> bool {
        send_cancelable(
            self.sender,
            SearchBatch {
                generation: self.generation,
                hits: Vec::new(),
                files_scanned: count,
                complete: false,
            },
            self.cancel,
            self.metrics,
        )
    }
}

/// Searches one non-binary file and returns at most the bounded result count.
fn find_hits(
    path: &str,
    bytes: &[u8],
    query: &SearchQuery,
    cancel: &CancelToken,
) -> Vec<SearchHit> {
    let pattern = query.pattern.as_bytes();
    let max_results = query.max_results_per_file.min(MAX_RESULTS_PER_FILE);
    let mut hits = Vec::new();
    if pattern.is_empty() || max_results == 0 || pattern.len() > bytes.len() {
        return hits;
    }
    let mut line = 1_u64;
    let mut column = 1_u64;
    for at in 0..bytes.len() {
        if at % 4_096 == 0 && cancel.is_cancelled() {
            break;
        }
        if at + pattern.len() <= bytes.len()
            && bytes_match(
                &bytes[at..at + pattern.len()],
                pattern,
                query.case_sensitive,
            )
            && (!query.whole_word || is_whole_word(bytes, at, at + pattern.len()))
        {
            hits.push(SearchHit {
                path: path.to_owned(),
                line,
                column,
                matched_text: String::from_utf8_lossy(&bytes[at..at + pattern.len()]).into_owned(),
            });
            if hits.len() >= max_results {
                break;
            }
        }
        if bytes[at] == b'\n' {
            line = line.saturating_add(1);
            column = 1;
        } else {
            column = column.saturating_add(1);
        }
    }
    hits
}

/// Compares bytes with optional ASCII case folding.
fn bytes_match(candidate: &[u8], pattern: &[u8], case_sensitive: bool) -> bool {
    candidate.len() == pattern.len()
        && candidate.iter().zip(pattern).all(|(left, right)| {
            if case_sensitive {
                left == right
            } else {
                left.eq_ignore_ascii_case(right)
            }
        })
}

/// Checks word boundaries while preserving non-ASCII bytes as word content.
fn is_whole_word(bytes: &[u8], start: usize, end: usize) -> bool {
    let before_is_word = start > 0 && is_word_byte(bytes[start - 1]);
    let after_is_word = end < bytes.len() && is_word_byte(bytes[end]);
    !before_is_word && !after_is_word
}

/// Returns whether a byte belongs to an identifier-like word.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

/// Retries a full bounded-channel send while checking cancellation every millisecond.
fn send_cancelable(
    sender: &SyncSender<SearchBatch>,
    batch: SearchBatch,
    cancel: &CancelToken,
    metrics: &SearchMetrics,
) -> bool {
    let mut pending = Some(batch);
    loop {
        if cancel.is_cancelled() {
            return false;
        }
        let Some(batch) = pending.take() else {
            return false;
        };
        match sender.try_send(batch) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(batch)) => {
                metrics.backpressure_events.fetch_add(1, Ordering::Relaxed);
                pending = Some(batch);
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}
