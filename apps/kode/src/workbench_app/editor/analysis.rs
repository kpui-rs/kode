// @author kongweiguang
#![deny(unsafe_code)]

//! Incremental edit-delta projection and background-document analysis scheduling.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use kode_core::services::DocumentId;
use kode_editor::{FoldingMap, Language};

use super::analysis_worker::AnalysisJob;
use super::{DocumentTab, EditDelta, EditorComposition, MAX_ANALYSIS_SNAPSHOT_BYTES};

impl EditorComposition {
    /// Applies one incremental edit delta without reading buffer text or rebuilding snapshots.
    pub(crate) fn apply_edit_delta(&mut self, delta: &EditDelta) {
        self.apply_edit_deltas(std::slice::from_ref(delta));
    }

    /// Applies sequential deltas in their recorded state order, preserving valid fold state.
    pub(crate) fn apply_edit_deltas(&mut self, deltas: &[EditDelta]) {
        for delta in deltas {
            self.folding.apply_edit(
                delta.old_start_line..delta.old_end_line,
                delta.inserted_lines,
                delta.new_total_lines,
            );
            if let Some(symbols) = self.symbols.as_mut() {
                symbols.shift_for_edit(delta);
            }
        }
        if !deltas.is_empty() {
            self.analysis_stale = true;
        }
    }

    /// Submits a snapshot job for one tab; `delay` drives typing debounce while `None` is immediate.
    pub(crate) fn submit_analysis(
        &mut self,
        tab: &DocumentTab,
        delay: Option<Duration>,
        now: Instant,
    ) -> bool {
        let document_id = tab.document_id();
        let same_document = self.active_analysis_document == Some(document_id);
        self.active_analysis_document = Some(document_id);
        self.worker.set_active_document(Some(document_id));
        let Some(language) = Language::from_path(tab.display_path()) else {
            self.cancel_active_projection(tab, document_id);
            return false;
        };
        let buffer = tab.buffer();
        if buffer.len() > MAX_ANALYSIS_SNAPSHOT_BYTES || self.worker.is_failed() {
            self.cancel_active_projection(tab, document_id);
            return false;
        }
        if !same_document {
            self.folding = FoldingMap::new(buffer.line_count());
            self.symbols = None;
        }
        let job = AnalysisJob {
            document_id,
            document_revision: buffer.revision().raw(),
            content_generation: buffer.source_generation().raw(),
            language_id: language.id().to_owned(),
            grammar_generation: self.grammar_generation(),
            snapshot: buffer.piece_tree_snapshot(),
            due_at: delay.and_then(|delay| now.checked_add(delay)),
            #[cfg(test)]
            panic_for_test: false,
        };
        self.analysis_stale = true;
        self.worker.submit(job);
        true
    }

    /// Waits a bounded interval for the active document's first result to publish.
    pub(super) fn wait_for_analysis(&mut self, tab: &DocumentTab, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let document_id = tab.document_id();
        loop {
            if self.poll_analysis(tab) {
                return;
            }
            if !self.worker.has_work_for(document_id) {
                return;
            }
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let remaining = deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(1));
            std::thread::sleep(remaining);
        }
    }

    /// Drains completed results and publishes only the active document's current identity.
    pub(crate) fn poll_analysis(&mut self, tab: &DocumentTab) -> bool {
        let poll = self.worker.poll();
        if let Some(failure) = poll.failure {
            self.record_issue(failure);
            self.degrade_analysis(tab.buffer().line_count());
            return true;
        }
        let current_generation = self.grammar_generation();
        let current_revision = tab.buffer().revision().raw();
        let current_source = tab.buffer().source_generation().raw();
        let mut published = false;
        let mut resubmit = false;
        for result in poll.results {
            if result.document_id != tab.document_id() {
                continue;
            }
            if result.document_revision != current_revision
                || result.content_generation != current_source
            {
                continue;
            }
            if result.grammar_generation != current_generation {
                resubmit = true;
                continue;
            }
            if let Some(error) = result.error {
                self.record_issue(error);
                continue;
            }
            if let Some(mut folding) = result.folding {
                for anchor in self.folding.collapsed_anchor_lines() {
                    let _ = folding.fold(anchor);
                }
                self.folding = folding;
            } else {
                self.folding = FoldingMap::new(tab.buffer().line_count());
            }
            self.symbols = result.outline;
            self.analysis_stale = false;
            #[cfg(test)]
            if let Some(text) = result.source_text {
                let _ =
                    self.mount_test_driver(tab.display_path(), tab.buffer().line_count(), &text);
            }
            published = true;
        }
        if resubmit && !self.worker.is_failed() {
            let _ = self.submit_analysis(tab, None, Instant::now());
        }
        published
    }

    /// Drains worker failure even when no document is currently active.
    pub(crate) fn poll_analysis_without_document(&mut self) -> bool {
        let poll = self.worker.poll();
        let Some(failure) = poll.failure else {
            return false;
        };
        self.record_issue(failure);
        self.folding = FoldingMap::default();
        self.symbols = None;
        self.analysis_stale = false;
        true
    }

    /// Flushes a pending job immediately and blocks until its result publishes or work drains.
    pub(crate) fn flush_analysis(&mut self, tab: &DocumentTab) -> bool {
        let document_id = tab.document_id();
        if !self.worker.has_work_for(document_id) {
            return false;
        }
        self.worker.flush_document(document_id);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if self.poll_analysis(tab) {
                return true;
            }
            if !self.worker.has_work_for(document_id) {
                return false;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Cancels pending analysis for documents no longer present in the registry.
    pub(crate) fn cancel_missing_analysis(&mut self, keep: &BTreeSet<DocumentId>) {
        self.worker.cancel_missing(keep);
        if self
            .active_analysis_document
            .is_some_and(|document_id| !keep.contains(&document_id))
        {
            self.active_analysis_document = None;
        }
    }

    /// Reports whether the worker owns any pending, in-flight, or undrained analysis work.
    #[cfg(test)]
    pub(crate) fn has_pending_analysis(&self) -> bool {
        self.worker.has_work()
    }

    /// Returns and clears the first analysis or worker failure waiting for the controller.
    pub(crate) fn take_analysis_issue(&mut self) -> Option<String> {
        self.analysis_issue.take()
    }

    /// Records one analysis issue without overwriting an earlier unread failure.
    pub(super) fn record_issue(&mut self, issue: String) {
        if self.analysis_issue.is_none() {
            self.analysis_issue = Some(issue);
        }
    }

    /// Degrades to empty folds and outline after a worker failure while editing stays responsive.
    pub(super) fn degrade_analysis(&mut self, line_count: u64) {
        self.folding = FoldingMap::new(line_count);
        self.symbols = None;
        self.analysis_stale = false;
        self.props = None;
        self.driver_state = None;
    }

    /// Cancels analysis and clears projections for plain-text or oversized active documents.
    fn cancel_active_projection(&mut self, tab: &DocumentTab, document_id: DocumentId) {
        self.worker.cancel_document(document_id);
        self.folding = FoldingMap::new(tab.buffer().line_count());
        self.symbols = None;
        self.analysis_stale = false;
        self.props = None;
        self.driver_state = None;
    }

    /// Reports whether folding/outline results are stale relative to the live buffer.
    #[cfg(test)]
    pub(crate) const fn analysis_stale(&self) -> bool {
        self.analysis_stale
    }

    /// Submits a synthetic job with caller-supplied identity for stale-result regression tests.
    #[cfg(test)]
    pub(crate) fn submit_synthetic_analysis_for_test(
        &mut self,
        document_id: DocumentId,
        document_revision: u64,
        content_generation: u64,
        grammar_generation: u64,
        text: &str,
    ) -> bool {
        let Ok(buffer) = kode_buffer::TextBuffer::new(text) else {
            return false;
        };
        self.worker.submit(AnalysisJob {
            document_id,
            document_revision,
            content_generation,
            language_id: "rust".to_owned(),
            grammar_generation,
            snapshot: buffer.piece_tree_snapshot(),
            due_at: None,
            panic_for_test: false,
        });
        true
    }

    /// Submits a worker-panicking job for the live tab identity to verify graceful degradation.
    #[cfg(test)]
    pub(crate) fn submit_panicking_analysis_for_test(&mut self, tab: &DocumentTab) -> bool {
        let Some(language) = Language::from_path(tab.display_path()) else {
            return false;
        };
        let buffer = tab.buffer();
        self.worker.submit(AnalysisJob {
            document_id: tab.document_id(),
            document_revision: buffer.revision().raw(),
            content_generation: buffer.source_generation().raw(),
            language_id: language.id().to_owned(),
            grammar_generation: self.grammar_generation(),
            snapshot: buffer.piece_tree_snapshot(),
            due_at: None,
            panic_for_test: true,
        });
        true
    }
}
