// @author kongweiguang
#![deny(unsafe_code)]

//! `FindBarState`, bounded 32-entry history, selection scope translation, and `>10 MiB`
//! chunked asynchronous streaming scanner with generation-fenced cancellation.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use kode_buffer::ByteOffset;

use super::matcher::{CompiledMatcher, FindOptions, MatchSpan};

/// Maximum exact match offsets retained in memory (`total_count` continues tracking).
pub const MAX_EXACT_MATCHES: usize = 100_000;
/// Maximum persisted entries in `query_history` and `replace_history`.
pub const MAX_HISTORY_ENTRIES: usize = 32;
/// Documents larger than `10 MiB` stream matches asynchronously in chunks.
pub const ASYNC_STREAM_THRESHOLD_BYTES: usize = 10 * 1024 * 1024;
/// Maximum matches emitted per async progress batch.
pub const FIND_BATCH_MATCH_LIMIT: usize = 4_096;
/// Time budget in milliseconds per async progress batch.
pub const FIND_BATCH_TIME_BUDGET_MS: u64 = 16;
/// Interactive debounce interval for documents `<= 10 MiB`.
pub const FIND_DEBOUNCE_MS: u64 = 40;
/// Background chunk size (`2 MiB`) keeping memory bounded during streaming scans.
const STREAM_CHUNK_BYTES: usize = 2 * 1024 * 1024;

/// Lifecycle status of the active in-file find session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FindStatus {
    #[default]
    Idle,
    Scanning,
    Ready,
    Error(String),
    Cancelled,
}

/// Incremental batch delivered from the background chunked scanner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindProgressBatch {
    pub generation: u64,
    pub doc_rev: u64,
    pub matches: Vec<MatchSpan>,
    pub total_seen: usize,
    pub done: bool,
}

/// Cooperative cancellation token shared with an active async scan worker.
#[derive(Clone, Debug, Default)]
pub struct FindCancelToken(Arc<AtomicBool>);

impl FindCancelToken {
    /// Creates an uncancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    /// Requests immediate cancellation of the owning scan worker.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Per-tab authoritative state for the floating Find & Replace card.
#[derive(Clone, Debug)]
pub struct FindBarState {
    pub visible: bool,
    pub replace_expanded: bool,
    pub query: String,
    pub replacement: String,
    pub options: FindOptions,
    pub selection_scope: Option<Range<ByteOffset>>,
    pub active_match_idx: Option<usize>,
    matches: Arc<[MatchSpan]>,
    pub total_count: usize,
    pub truncated: bool,
    pub generation: u64,
    pub doc_rev: u64,
    pub status: FindStatus,
    pub regex_error: Option<String>,
    pub query_history: VecDeque<String>,
    pub replace_history: VecDeque<String>,
    pub card_overlaps_active_match: bool,
}

impl Default for FindBarState {
    fn default() -> Self {
        Self::new()
    }
}

impl FindBarState {
    /// Creates a closed, idle find bar state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            visible: false,
            replace_expanded: false,
            query: String::new(),
            replacement: String::new(),
            options: FindOptions::default(),
            selection_scope: None,
            active_match_idx: None,
            matches: Arc::from([]),
            total_count: 0,
            truncated: false,
            generation: 0,
            doc_rev: 0,
            status: FindStatus::Idle,
            regex_error: None,
            query_history: VecDeque::new(),
            replace_history: VecDeque::new(),
            card_overlaps_active_match: false,
        }
    }

    /// Advances generation, clears old results, and marks the session `Scanning`.
    pub fn begin_generation(&mut self, doc_rev: u64) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.doc_rev = doc_rev;
        self.matches = Arc::from([]);
        self.total_count = 0;
        self.truncated = false;
        self.active_match_idx = None;
        self.regex_error = None;
        self.status = FindStatus::Scanning;
        self.generation
    }

    /// Stores a completed synchronous match list (capped at `MAX_EXACT_MATCHES`).
    pub fn set_matches(&mut self, mut matches: Vec<MatchSpan>, total_count: usize) {
        if matches.len() > MAX_EXACT_MATCHES {
            matches.truncate(MAX_EXACT_MATCHES);
            self.truncated = true;
        } else {
            self.truncated = total_count > matches.len();
        }
        self.total_count = total_count;
        self.active_match_idx = (!matches.is_empty()).then_some(0);
        self.matches = Arc::from(matches);
        self.regex_error = None;
        self.status = FindStatus::Ready;
    }

    /// Applies an async progress batch, rejecting stale generations cleanly.
    pub fn apply_progress_batch(&mut self, batch: FindProgressBatch) -> bool {
        if batch.generation != self.generation || batch.doc_rev != self.doc_rev {
            return false;
        }
        let mut combined: Vec<MatchSpan> = self.matches.iter().copied().collect();
        let remaining = MAX_EXACT_MATCHES.saturating_sub(combined.len());
        if batch.matches.len() > remaining {
            combined.extend_from_slice(&batch.matches[..remaining]);
            self.truncated = true;
        } else {
            combined.extend_from_slice(&batch.matches);
        }
        self.total_count = batch.total_seen.max(combined.len());
        if self.active_match_idx.is_none() && !combined.is_empty() {
            self.active_match_idx = Some(0);
        }
        self.matches = Arc::from(combined);
        if batch.done {
            self.status = FindStatus::Ready;
        } else {
            self.status = FindStatus::Scanning;
        }
        true
    }

    /// Returns all retained exact match spans.
    #[must_use]
    pub fn matches(&self) -> &[MatchSpan] {
        &self.matches
    }

    /// Returns the currently selected match span, if any.
    #[must_use]
    pub fn active_match(&self) -> Option<MatchSpan> {
        let idx = self.active_match_idx?;
        self.matches.get(idx).copied()
    }

    /// Advances to the next match (wrapping around).
    pub fn next_match(&mut self) -> Option<MatchSpan> {
        let len = self.matches.len();
        if len == 0 {
            self.active_match_idx = None;
            return None;
        }
        let next = self.active_match_idx.map_or(0, |i| (i + 1) % len);
        self.active_match_idx = Some(next);
        self.matches.get(next).copied()
    }

    /// Steps to the previous match (wrapping around).
    pub fn prev_match(&mut self) -> Option<MatchSpan> {
        let len = self.matches.len();
        if len == 0 {
            self.active_match_idx = None;
            return None;
        }
        let prev = self.active_match_idx.map_or(len - 1, |i| (i + len - 1) % len);
        self.active_match_idx = Some(prev);
        self.matches.get(prev).copied()
    }

    /// Returns `(start, end)` tuples for every retained match (`Ctrl+Alt+Shift+J` multi-cursor).
    #[must_use]
    pub fn all_selection_ranges(&self) -> Vec<(u64, u64)> {
        self.matches
            .iter()
            .map(|m| (m.start_byte, m.end_byte))
            .collect()
    }

    /// Translates the locked `Find in Selection` byte scope across an edit safely.
    pub fn translate_selection_scope(
        &mut self,
        edit_start: u64,
        edit_end: u64,
        new_len: u64,
        doc_len: u64,
    ) {
        let Some(scope) = self.selection_scope.as_mut() else {
            return;
        };
        let old_span = edit_end.saturating_sub(edit_start);
        let shift = |pos: u64| -> u64 {
            let shifted = if pos <= edit_start {
                pos
            } else if pos >= edit_end {
                if new_len >= old_span {
                    pos.saturating_add(new_len - old_span)
                } else {
                    pos.saturating_sub(old_span - new_len)
                }
            } else {
                edit_start.saturating_add(new_len)
            };
            shifted.min(doc_len)
        };
        let s = shift(scope.start.0);
        let e = shift(scope.end.0).max(s);
        *scope = ByteOffset(s)..ByteOffset(e);
    }

    /// Pushes `query` into the bounded 32-entry MRU history.
    pub fn record_query_history(&mut self, query: &str) {
        push_history(&mut self.query_history, query);
    }

    /// Pushes `replacement` into the bounded 32-entry MRU history.
    pub fn record_replace_history(&mut self, replacement: &str) {
        push_history(&mut self.replace_history, replacement);
    }

    /// Formats the `tabular-nums` match counter badge (`3 / 128`, `0 / 0`, `3 / 128+`).
    #[must_use]
    pub fn counter_label(&self) -> String {
        if self.regex_error.is_some() {
            return "0 / 0".to_string();
        }
        let current = self.active_match_idx.map_or(0, |i| i + 1);
        let plus = if self.truncated || self.status == FindStatus::Scanning {
            "+"
        } else {
            ""
        };
        format!("{current} / {}{plus}", self.total_count)
    }

    /// Returns the recommended card opacity (`0.35` when overlapping an active match on lines 1-3).
    #[must_use]
    pub const fn card_opacity(&self) -> f32 {
        if self.card_overlaps_active_match {
            0.35
        } else {
            1.0
        }
    }
}

fn push_history(history: &mut VecDeque<String>, value: &str) {
    if value.is_empty() {
        return;
    }
    history.retain(|entry| entry != value);
    if history.len() >= MAX_HISTORY_ENTRIES {
        history.pop_back();
    }
    history.push_front(value.to_string());
}

/// Background chunked scanner for `>10 MiB` documents with immediate generation cancellation.
#[derive(Debug)]
pub struct FindStreamScanner {
    cancel: FindCancelToken,
    rx: mpsc::Receiver<FindProgressBatch>,
    worker: Option<JoinHandle<()>>,
}

impl FindStreamScanner {
    /// Starts a background chunked scan over `bytes`, streaming batches over an MPSC channel.
    pub fn spawn(
        bytes: Arc<[u8]>,
        matcher: CompiledMatcher,
        generation: u64,
        doc_rev: u64,
    ) -> Self {
        let cancel = FindCancelToken::new();
        let worker_cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("kode-find-scan".to_string())
            .spawn(move || {
                run_chunked_scan(bytes, matcher, generation, doc_rev, worker_cancel, tx);
            })
            .ok();
        Self {
            cancel,
            rx,
            worker,
        }
    }

    /// Cancels the active background worker without blocking the UI thread.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Drains all currently queued progress batches without blocking.
    pub fn poll_batches(&self) -> Vec<FindProgressBatch> {
        let mut out = Vec::new();
        while let Ok(batch) = self.rx.try_recv() {
            out.push(batch);
        }
        out
    }

    /// Blocks until the worker finishes (used by deterministic headless tests).
    pub fn drain_until_done(mut self) -> Vec<FindProgressBatch> {
        let mut out = Vec::new();
        while let Ok(batch) = self.rx.recv() {
            let done = batch.done;
            out.push(batch);
            if done {
                break;
            }
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        out
    }
}

impl Drop for FindStreamScanner {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_chunked_scan(
    bytes: Arc<[u8]>,
    matcher: CompiledMatcher,
    generation: u64,
    doc_rev: u64,
    cancel: FindCancelToken,
    tx: mpsc::Sender<FindProgressBatch>,
) {
    let mut offset = 0_usize;
    let mut total_seen = 0_usize;
    let mut pending = Vec::new();
    let mut batch_started = Instant::now();
    let budget = Duration::from_millis(FIND_BATCH_TIME_BUDGET_MS);

    while offset < bytes.len() {
        if cancel.is_cancelled() {
            return;
        }
        let mut end = offset.saturating_add(STREAM_CHUNK_BYTES).min(bytes.len());
        if end < bytes.len() {
            while end > offset && bytes[end - 1] != b'\n' {
                end -= 1;
            }
            if end == offset {
                end = offset.saturating_add(STREAM_CHUNK_BYTES).min(bytes.len());
            }
        }
        let chunk_str = String::from_utf8_lossy(&bytes[offset..end]);
        let Ok((hits, count)) =
            matcher.find_all_in_scope(&chunk_str, None, offset as u64, MAX_EXACT_MATCHES)
        else {
            let _ = tx.send(FindProgressBatch {
                generation,
                doc_rev,
                matches: Vec::new(),
                total_seen,
                done: true,
            });
            return;
        };
        total_seen = total_seen.saturating_add(count);
        pending.extend(hits);
        offset = end;

        if pending.len() >= FIND_BATCH_MATCH_LIMIT || batch_started.elapsed() >= budget {
            let batch_matches = std::mem::take(&mut pending);
            if tx
                .send(FindProgressBatch {
                    generation,
                    doc_rev,
                    matches: batch_matches,
                    total_seen,
                    done: false,
                })
                .is_err()
            {
                return;
            }
            batch_started = Instant::now();
        }
    }
    if cancel.is_cancelled() {
        return;
    }
    let _ = tx.send(FindProgressBatch {
        generation,
        doc_rev,
        matches: pending,
        total_seen,
        done: true,
    });
}
