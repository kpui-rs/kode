// @author kongweiguang
#![deny(unsafe_code)]

//! Incremental edit-delta application and deferred analysis scheduling for the editor projection.

use std::time::{Duration, Instant};

use kode_core::services::DocumentId;
use kode_editor::{FoldingMap, Language, LocalSymbolIndex};

use super::{
    DocumentTab, EditDelta, EditorComposition, MAX_EAGER_EDITOR_SNAPSHOT_BYTES, PendingAnalysis,
    outline::OutlineIndex, read_buffer_text,
};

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

    /// Schedules or resets the debounced full analysis timer for one document.
    pub(crate) fn schedule_analysis(
        &mut self,
        document_id: DocumentId,
        now: Instant,
        delay: Duration,
    ) {
        self.analysis_stale = true;
        self.pending_analysis = Some(PendingAnalysis {
            document_id,
            due_at: now.checked_add(delay).unwrap_or(now),
        });
    }

    /// Removes and returns a pending analysis request when its debounce window has elapsed.
    pub(crate) fn take_due_analysis(&mut self, now: Instant) -> Option<DocumentId> {
        let pending = self.pending_analysis?;
        if now < pending.due_at {
            return None;
        }
        self.pending_analysis = None;
        Some(pending.document_id)
    }

    /// Removes and returns any pending analysis request regardless of its timer.
    pub(crate) fn take_pending_analysis(&mut self) -> Option<DocumentId> {
        self.pending_analysis
            .take()
            .map(|pending| pending.document_id)
    }

    /// Reports whether folding/outline results are stale relative to the live buffer.
    #[cfg(test)]
    pub(crate) const fn analysis_stale(&self) -> bool {
        self.analysis_stale
    }

    /// Rebuilds deferred analysis without constructing `EditorDocument` or `EditorDriver`.
    pub(crate) fn rebuild_analysis(&mut self, tab: &DocumentTab) -> Result<(), String> {
        let Some(language) = Language::from_path(tab.display_path()) else {
            self.folding = FoldingMap::new(tab.buffer().line_count());
            self.symbols = None;
            self.analysis_stale = false;
            return Ok(());
        };
        let language_id = language.id();
        if tab.buffer().len() <= MAX_EAGER_EDITOR_SNAPSHOT_BYTES {
            let text = read_buffer_text(tab.buffer())
                .map_err(|error| format!("editor analysis snapshot failed: {error}"))?;
            self.rebuild_from_text(language_id, &text, true)?;
        } else {
            self.folding = FoldingMap::new(tab.buffer().line_count());
            self.symbols = None;
            self.analysis_stale = false;
        }
        Ok(())
    }

    /// Rebuilds folding and outline from source text, optionally preserving collapsed anchors.
    pub(super) fn rebuild_from_text(
        &mut self,
        language_id: &str,
        text: &str,
        preserve_folds: bool,
    ) -> Result<(), String> {
        let provider = self
            .grammars
            .get(language_id)
            .ok_or_else(|| format!("grammar '{language_id}' is not installed"))?;
        let mut folding = FoldingMap::from_provider(provider.as_ref(), text)
            .map_err(|error| format!("token-aware folding failed: {error}"))?;
        if preserve_folds {
            for anchor in self.folding.collapsed_anchor_lines() {
                let _ = folding.fold(anchor);
            }
        }
        self.folding = folding;
        let local = LocalSymbolIndex::build(provider.as_ref(), text)
            .map_err(|error| format!("local outline build failed: {error}"))?;
        self.symbols = Some(OutlineIndex::from_local(&local));
        self.analysis_stale = false;
        Ok(())
    }
}
