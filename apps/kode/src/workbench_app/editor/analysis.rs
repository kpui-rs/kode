// @author kongweiguang
#![deny(unsafe_code)]

//! Incremental edit-delta projection and background analysis polling.

mod cache;
mod highlight;

use std::time::{Duration, Instant};

use kode_core::services::{DocumentId, ViewId};
use kode_editor::{FoldingMap, Language};

use super::analysis_worker::AnalysisJob;
use super::{
    DocumentAnalysisState, DocumentTab, EditDelta, EditorComposition, MAX_ANALYSIS_SNAPSHOT_BYTES,
};

impl EditorComposition {
    /// Applies one incremental edit delta to the shared analysis and every owning view projection.
    pub(crate) fn apply_edit_delta(
        &mut self,
        document_id: DocumentId,
        delta: &EditDelta,
        document_revision: u64,
        content_generation: u64,
        new_total_lines: u64,
    ) {
        self.apply_edit_deltas(
            document_id,
            std::slice::from_ref(delta),
            document_revision,
            content_generation,
            new_total_lines,
        );
    }

    /// Applies sequential deltas in their recorded state order without reading full buffer text.
    pub(crate) fn apply_edit_deltas(
        &mut self,
        document_id: DocumentId,
        deltas: &[EditDelta],
        document_revision: u64,
        content_generation: u64,
        new_total_lines: u64,
    ) {
        if deltas.is_empty() {
            self.highlight_cache
                .borrow_mut()
                .reset_document(document_id, document_revision);
        } else {
            self.highlight_cache.borrow_mut().apply_edit_deltas(
                document_id,
                deltas,
                document_revision,
                new_total_lines,
            );
        }
        if let Some(state) = self.analyses.get_mut(&document_id) {
            for delta in deltas {
                state.folding.apply_edit(
                    delta.old_start_line..delta.old_end_line,
                    delta.inserted_lines,
                    delta.new_total_lines,
                );
                if let Some(symbols) = state.symbols.as_mut() {
                    symbols.shift_for_edit(delta);
                }
            }
            state.revision = document_revision;
            state.source_generation = content_generation;
            state.line_count = new_total_lines;
            if !deltas.is_empty() {
                state.stale = true;
            }
        } else {
            self.analyses.insert(
                document_id,
                DocumentAnalysisState {
                    folding: FoldingMap::new(new_total_lines),
                    symbols: None,
                    revision: document_revision,
                    source_generation: content_generation,
                    line_count: new_total_lines,
                    stale: true,
                },
            );
        }
        for view in self
            .view_folds
            .values_mut()
            .filter(|state| state.document_id == document_id)
        {
            for delta in deltas {
                view.folding.apply_edit(
                    delta.old_start_line..delta.old_end_line,
                    delta.inserted_lines,
                    delta.new_total_lines,
                );
            }
        }
    }

    /// Records a new buffer identity without discarding the last known projections.
    pub(crate) fn note_document_identity(
        &mut self,
        document_id: DocumentId,
        revision: u64,
        source_generation: u64,
        line_count: u64,
    ) {
        if let Some(state) = self.analyses.get_mut(&document_id)
            && (state.revision != revision
                || state.source_generation != source_generation
                || state.line_count != line_count)
        {
            state.revision = revision;
            state.source_generation = source_generation;
            state.line_count = line_count;
            state.stale = true;
            self.highlight_cache
                .borrow_mut()
                .reset_document(document_id, revision);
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
        let buffer = tab.buffer();
        let revision = buffer.revision().raw();
        let source_generation = buffer.source_generation().raw();
        let line_count = buffer.line_count();
        let Some(language) = Language::from_path(tab.display_path()) else {
            self.skip_document_analysis(document_id, revision, source_generation, line_count);
            return false;
        };
        if buffer.len() > MAX_ANALYSIS_SNAPSHOT_BYTES || self.worker.is_failed() {
            self.skip_document_analysis(document_id, revision, source_generation, line_count);
            return false;
        }
        let job = AnalysisJob {
            document_id,
            document_revision: revision,
            content_generation: source_generation,
            language_id: language.id().to_owned(),
            grammar_generation: self.grammar_generation(),
            snapshot: buffer.piece_tree_snapshot(),
            due_at: delay.and_then(|delay| now.checked_add(delay)),
            #[cfg(test)]
            panic_for_test: false,
        };
        let state = self
            .analyses
            .entry(document_id)
            .or_insert_with(|| DocumentAnalysisState {
                folding: FoldingMap::new(line_count),
                symbols: None,
                revision,
                source_generation,
                line_count,
                stale: true,
            });
        state.revision = revision;
        state.source_generation = source_generation;
        state.line_count = line_count;
        state.stale = true;
        self.worker.submit(job);
        true
    }

    /// Resets one document to an empty projection when analysis is skipped or stops.
    fn skip_document_analysis(
        &mut self,
        document_id: DocumentId,
        revision: u64,
        source_generation: u64,
        line_count: u64,
    ) {
        self.worker.cancel_document(document_id);
        self.highlight_cache
            .borrow_mut()
            .note_fallback(document_id, revision);
        self.analyses.insert(
            document_id,
            DocumentAnalysisState {
                folding: FoldingMap::new(line_count),
                symbols: None,
                revision,
                source_generation,
                line_count,
                stale: false,
            },
        );
        for state in self
            .view_folds
            .values_mut()
            .filter(|state| state.document_id == document_id)
        {
            state.folding = FoldingMap::new(line_count);
        }
    }

    /// Waits a bounded interval for one document's first result to publish.
    pub(super) fn wait_for_document(&mut self, tab: &DocumentTab, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let document_id = tab.document_id();
        loop {
            let _ = self.poll_analysis(Some(tab));
            let done = self
                .analyses
                .get(&document_id)
                .is_none_or(|state| !state.stale);
            if done || !self.worker.has_work_for(document_id) {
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

    /// Drains completed results and publishes matches for every cached document identity.
    #[allow(
        clippy::too_many_lines,
        reason = "One poll drains analysis results, syntax chunks, failures, and stale-identity gates"
    )]
    pub(crate) fn poll_analysis(&mut self, _active_tab: Option<&DocumentTab>) -> bool {
        let poll = self.worker.poll();
        if let Some(failure) = poll.failure {
            self.record_issue(failure);
            self.degrade_all_analysis();
            return true;
        }
        let current_generation = self.grammar_generation();
        let mut published = false;
        for chunk in poll.chunks {
            match self.highlight_cache.borrow_mut().accept_chunk(chunk) {
                crate::workbench_app::syntax::highlight::ChunkAcceptance::Accepted => {
                    published = true;
                }
                crate::workbench_app::syntax::highlight::ChunkAcceptance::Fallback
                | crate::workbench_app::syntax::highlight::ChunkAcceptance::Stale => {}
            }
        }
        for result in poll.results {
            let document_id = result.document_id;
            let matches_identity = self.analyses.get(&document_id).is_some_and(|state| {
                state.revision == result.document_revision
                    && state.source_generation == result.content_generation
            });
            if !matches_identity {
                continue;
            }
            if result.grammar_generation != current_generation {
                if let Some(state) = self.analyses.get_mut(&document_id) {
                    state.stale = true;
                }
                continue;
            }
            let line_count = self
                .analyses
                .get(&document_id)
                .map_or(0, |state| state.line_count);
            if let Some(error) = result.error {
                self.record_issue(error);
                if let Some(state) = self.analyses.get_mut(&document_id) {
                    state.stale = false;
                }
                continue;
            }
            let base = result
                .folding
                .unwrap_or_else(|| FoldingMap::new(line_count));
            let pending = self.pending_folds.remove(&document_id);
            if let Some(state) = self.analyses.get_mut(&document_id) {
                state.folding = base.clone();
                state.symbols = result.outline;
                state.stale = false;
            }
            let view_ids: Vec<ViewId> = self
                .view_folds
                .iter()
                .filter(|(_, state)| state.document_id == document_id)
                .map(|(&view_id, _)| view_id)
                .collect();
            for view_id in view_ids {
                // Preserve collapse only when the refreshed analysis still has a region with the
                // same start anchor *and* original range; otherwise unfold so stale anchors can't
                // hide a now-different block.
                let prev_collapsed: Vec<(u64, u64)> = self
                    .view_folds
                    .get(&view_id)
                    .map(|state| {
                        state
                            .folding
                            .regions()
                            .iter()
                            .filter(|region| region.is_collapsed())
                            .map(|region| (region.start_line(), region.end_line()))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut next = base.clone();
                for (start, end) in prev_collapsed {
                    if next
                        .regions()
                        .iter()
                        .any(|region| region.start_line() == start && region.end_line() == end)
                    {
                        let _ = next.fold(start);
                    }
                }
                if let Some(pending) = pending.as_ref()
                    && (pending.view_id.is_none() || pending.view_id == Some(view_id))
                {
                    for &line in &pending.lines {
                        let _ = next.fold(line);
                    }
                }
                if let Some(state) = self.view_folds.get_mut(&view_id) {
                    state.folding = next;
                }
            }
            published = true;
        }
        published
    }

    /// Flushes a pending job immediately and blocks until its result publishes or work drains.
    pub(crate) fn flush_analysis(&mut self, tab: &DocumentTab) -> bool {
        let document_id = tab.document_id();
        if !self.worker.has_work_for(document_id) {
            return false;
        }
        self.worker.flush_document(document_id);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut published = false;
        loop {
            published |= self.poll_analysis(Some(tab));
            let done = self
                .analyses
                .get(&document_id)
                .is_none_or(|state| !state.stale);
            if published && done {
                return true;
            }
            if !self.worker.has_work_for(document_id) {
                return published;
            }
            if Instant::now() >= deadline {
                return published;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Expands placeholder folding for large files as background sparse indexing advances.
    ///
    /// Leaves completed or pending Tree-sitter analyses untouched (`symbols.is_some()` or `stale`).
    pub(crate) fn update_sparse_line_count(&mut self, document_id: DocumentId, line_count: u64) {
        if let Some(state) = self.analyses.get_mut(&document_id)
            && !state.stale
            && state.symbols.is_none()
            && state.line_count != line_count
        {
            state.line_count = line_count;
            state.folding = FoldingMap::new(line_count);
        }
        for state in self
            .view_folds
            .values_mut()
            .filter(|state| state.document_id == document_id)
        {
            if state.folding.physical_line_count() != line_count
                && state.folding.regions().is_empty()
            {
                state.folding = FoldingMap::new(line_count);
            }
        }
    }

    /// Degrades every document to empty folds and outline after a worker failure.
    pub(super) fn degrade_all_analysis(&mut self) {
        self.highlight_cache.borrow_mut().clear();
        for state in self.analyses.values_mut() {
            state.folding = FoldingMap::new(state.line_count);
            state.symbols = None;
            state.stale = false;
        }
        for state in self.view_folds.values_mut() {
            let line_count = state.folding.physical_line_count();
            state.folding = FoldingMap::new(line_count);
        }
        self.pending_folds.clear();
    }

    /// Reports whether the active document has a pending background rebuild.
    #[cfg(test)]
    pub(crate) fn analysis_stale(&self) -> bool {
        self.active_document_id()
            .and_then(|document_id| self.analyses.get(&document_id))
            .is_some_and(|state| state.stale)
    }

    /// Reports whether the worker owns any pending, in-flight, or undrained analysis work.
    #[cfg(test)]
    pub(crate) fn has_pending_analysis(&self) -> bool {
        self.worker.has_work()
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
