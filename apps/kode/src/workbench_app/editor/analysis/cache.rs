// @author kongweiguang
#![deny(unsafe_code)]

//! Per-document analysis cache lifecycle and per-view fold ownership.

use std::collections::BTreeSet;
use std::time::Instant;

use kode_core::services::{DocumentId, ViewId};
use kode_editor::FoldingMap;

use super::super::{
    DocumentAnalysisState, DocumentTab, EditorComposition, PendingFoldRestore,
    SYNC_OPEN_ANALYSIS_BYTES, SYNC_OPEN_ANALYSIS_WAIT, ViewFoldState,
};

impl EditorComposition {
    /// Synchronizes per-view fold ownership with the live registry view bindings.
    pub(crate) fn sync_views(
        &mut self,
        bindings: &[(ViewId, DocumentId, u64)],
        active_view: Option<ViewId>,
    ) {
        let keep_views: BTreeSet<ViewId> = bindings.iter().map(|(view, _, _)| *view).collect();
        self.view_folds.retain(|view, _| keep_views.contains(view));
        for &(view_id, document_id, line_count) in bindings {
            let same_document = self
                .view_folds
                .get(&view_id)
                .is_some_and(|state| state.document_id == document_id);
            if same_document {
                continue;
            }
            let sibling = self
                .view_folds
                .iter()
                .find(|entry| *entry.0 != view_id && entry.1.document_id == document_id)
                .map(|(_, state)| state.folding.clone());
            let folding = sibling.unwrap_or_else(|| {
                self.analyses.get(&document_id).map_or_else(
                    || FoldingMap::new(line_count),
                    |state| state.folding.clone(),
                )
            });
            self.view_folds.insert(
                view_id,
                ViewFoldState {
                    document_id,
                    folding,
                },
            );
        }
        self.active_view = active_view.filter(|view| self.view_folds.contains_key(view));
        let active_document = self
            .active_view
            .and_then(|view| self.view_folds.get(&view))
            .map(|state| state.document_id);
        self.worker.set_active_document(active_document);
        self.highlight_cache
            .borrow_mut()
            .set_active_document(active_document);
    }

    /// Replaces one document's content projection, dropping stale analysis before resubmission.
    pub(crate) fn replace_document(&mut self, tab: &DocumentTab) -> Result<(), String> {
        let document_id = tab.document_id();
        let buffer = tab.buffer();
        let revision = buffer.revision().raw();
        let source_generation = buffer.source_generation().raw();
        let line_count = buffer.line_count();
        let bounded_wait = buffer.len() <= SYNC_OPEN_ANALYSIS_BYTES;
        self.worker.cancel_document(document_id);
        self.highlight_cache
            .borrow_mut()
            .reset_document(document_id, revision);
        self.analyses.insert(
            document_id,
            DocumentAnalysisState {
                folding: FoldingMap::new(line_count),
                symbols: None,
                revision,
                source_generation,
                line_count,
                stale: true,
            },
        );
        for state in self
            .view_folds
            .values_mut()
            .filter(|state| state.document_id == document_id)
        {
            state.folding = FoldingMap::new(line_count);
        }
        let submitted = self.submit_analysis(tab, None, Instant::now());
        if submitted && bounded_wait {
            self.wait_for_document(tab, SYNC_OPEN_ANALYSIS_WAIT);
        }
        Ok(())
    }

    /// Displays cached analysis on a switch, submitting only when stale work is missing.
    pub(crate) fn ensure_analysis(
        &mut self,
        tab: &DocumentTab,
        delay: Option<std::time::Duration>,
        now: Instant,
    ) -> bool {
        let document_id = tab.document_id();
        let buffer = tab.buffer();
        let revision = buffer.revision().raw();
        let source_generation = buffer.source_generation().raw();
        let line_count = buffer.line_count();
        let Some(state) = self.analyses.get(&document_id) else {
            let _ = self.replace_document(tab);
            return true;
        };
        if state.revision != revision
            || state.source_generation != source_generation
            || state.line_count != line_count
        {
            let _ = self.replace_document(tab);
            return true;
        }
        if state.stale && !self.worker.has_work_for(document_id) && !self.worker.is_failed() {
            return self.submit_analysis(tab, delay, now);
        }
        false
    }

    /// Reports whether a live document needs a fresh background submission.
    pub(crate) fn document_needs_submission(&self, document_id: DocumentId) -> bool {
        self.analyses
            .get(&document_id)
            .is_some_and(|state| state.stale)
            && !self.worker.has_work_for(document_id)
            && !self.worker.is_failed()
    }

    /// Returns the active document identity tracked by the editor composition.
    #[cfg(test)]
    pub(super) fn active_document_id(&self) -> Option<DocumentId> {
        let view_id = self.active_view?;
        self.view_folds.get(&view_id).map(|state| state.document_id)
    }

    /// Records session folds and applies them once when this document's analysis publishes.
    pub(crate) fn set_pending_fold_restore(
        &mut self,
        document_id: DocumentId,
        view_id: Option<ViewId>,
        lines: Vec<u64>,
    ) {
        self.pending_folds.remove(&document_id);
        if lines.is_empty() {
            return;
        }
        let ready = self
            .analyses
            .get(&document_id)
            .is_some_and(|state| !state.stale);
        if !ready {
            self.pending_folds
                .insert(document_id, PendingFoldRestore { view_id, lines });
            return;
        }
        let target = view_id.or(self.active_view);
        if let Some(view_id) = target
            && let Some(view) = self.view_folds.get_mut(&view_id)
            && view.document_id == document_id
        {
            for &line in &lines {
                let _ = view.folding.fold(line);
            }
        }
    }

    /// Cancels pending analysis and drops caches for documents no longer present in the registry.
    pub(crate) fn cancel_missing_analysis(&mut self, keep: &BTreeSet<DocumentId>) {
        self.worker.cancel_missing(keep);
        self.highlight_cache.borrow_mut().retain_documents(keep);
        self.analyses
            .retain(|document_id, _| keep.contains(document_id));
        self.pending_folds
            .retain(|document_id, _| keep.contains(document_id));
        self.view_folds
            .retain(|_, state| keep.contains(&state.document_id));
        if self
            .active_view
            .is_some_and(|view| !self.view_folds.contains_key(&view))
        {
            self.active_view = None;
        }
    }

    /// Removes one document's cached analysis and cancels its pending or in-flight job.
    pub(crate) fn remove_document_analysis(&mut self, document_id: DocumentId) {
        self.worker.cancel_document(document_id);
        self.highlight_cache
            .borrow_mut()
            .remove_document(document_id);
        self.analyses.remove(&document_id);
        self.pending_folds.remove(&document_id);
        self.view_folds
            .retain(|_, state| state.document_id != document_id);
        if self
            .active_view
            .is_some_and(|view| !self.view_folds.contains_key(&view))
        {
            self.active_view = None;
        }
    }

    /// Returns how many documents retain cached analysis entries for lifecycle assertions.
    #[cfg(test)]
    pub(crate) fn cached_analysis_document_count(&self) -> usize {
        self.analyses.len()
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
}
