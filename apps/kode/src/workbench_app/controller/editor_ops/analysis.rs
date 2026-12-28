// @author kongweiguang
#![deny(unsafe_code)]

//! Deferred editor analysis scheduling and history-step projection helpers.

use std::collections::BTreeSet;
use std::time::Instant;

use kode_buffer::{ByteOffset, TextBuffer};
use kode_core::services::DocumentId;

use super::super::KodeWorkbench;
use crate::workbench_app::editor::{ANALYSIS_DEBOUNCE, EditDelta};

#[cfg(test)]
mod analysis_tests;
use crate::workbench_app::lsp::LspIntegration;

impl KodeWorkbench {
    /// Submits a debounced background snapshot job instead of reading full text on the UI thread.
    pub(crate) fn request_analysis(&mut self, document_id: DocumentId) {
        let Some(tab) = self.registry.document(document_id) else {
            return;
        };
        let _ = self
            .editor
            .submit_analysis(tab, Some(ANALYSIS_DEBOUNCE), Instant::now());
    }

    /// Flushes the active document's pending job immediately for tests and explicit flush hooks.
    pub(crate) fn flush_deferred_analysis(&mut self) -> bool {
        let Some(document_id) = self.registry.active_document_id() else {
            return false;
        };
        let Some(tab) = self.registry.document(document_id) else {
            return false;
        };
        let published = self.editor.flush_analysis(tab);
        self.record_analysis_issue();
        published
    }

    /// Drains completed background analysis, publishing only matching current document identities.
    pub(crate) fn poll_deferred_analysis(&mut self, _now: Instant) -> bool {
        let keep: BTreeSet<DocumentId> = self
            .registry
            .documents()
            .map(|entry| entry.document_id())
            .collect();
        self.editor.cancel_missing_analysis(&keep);
        let Some(document_id) = self.registry.active_document_id() else {
            let published = self.editor.poll_analysis_without_document();
            self.record_analysis_issue();
            return published;
        };
        let Some(tab) = self.registry.document(document_id) else {
            return false;
        };
        let published = self.editor.poll_analysis(tab);
        self.record_analysis_issue();
        published
    }

    /// Injects a background worker panic for graceful degradation regression coverage.
    #[cfg(test)]
    pub(crate) fn inject_analysis_panic_for_test(&mut self) -> bool {
        let Some(document_id) = self.registry.active_document_id() else {
            return false;
        };
        let Some(tab) = self.registry.document(document_id) else {
            return false;
        };
        self.editor.submit_panicking_analysis_for_test(tab)
    }

    /// Surfaces the first pending analysis failure through the bounded service-error queue.
    fn record_analysis_issue(&mut self) {
        let Some(issue) = self.editor.take_analysis_issue() else {
            return;
        };
        if !self
            .service_errors
            .iter()
            .any(|existing| existing == &issue)
        {
            self.push_service_error(issue);
        }
    }

    /// Shared undo/redo execution path keeping cursor clamping and projections synchronized.
    #[allow(
        clippy::too_many_lines,
        reason = "Undo/redo keeps buffer, projection, view, and LSP stamp updates atomic in one path"
    )]
    pub(super) fn apply_history_step(&mut self, is_undo: bool) -> Result<bool, String> {
        let _ = self.poll_deferred_analysis(Instant::now());
        let Some(document_id) = self.registry.active_document_id() else {
            return Ok(false);
        };
        let (changed, restored_cursor, applied_deltas, file_backed) = {
            let Some(entry) = self.undo_history.get_mut(&document_id) else {
                return Ok(false);
            };
            let tab = self
                .registry
                .document_mut(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            let result = if is_undo {
                entry.tree.undo(tab.buffer_mut())
            } else {
                entry.tree.redo(tab.buffer_mut())
            };
            let changed = result.map_err(|error| {
                let verb = if is_undo { "undo" } else { "redo" };
                format!("document {verb} failed: {error}")
            })?;
            let (restored_cursor, applied_deltas) = if changed {
                let restore = entry.pop_transition(is_undo);
                if let Some(restore) = restore {
                    let deltas: Vec<EditDelta> = if is_undo {
                        restore
                            .forward_deltas
                            .iter()
                            .rev()
                            .map(EditDelta::inverted)
                            .collect()
                    } else {
                        restore.forward_deltas.clone()
                    };
                    if !deltas.is_empty() {
                        self.editor.apply_edit_deltas(&deltas);
                        let grammar_generation = self.editor.grammar_generation();
                        sync_lsp_after_history_deltas(
                            &mut self.lsp,
                            tab.buffer(),
                            &deltas,
                            grammar_generation,
                        )?;
                        (Some(restore), true)
                    } else {
                        self.editor.refresh(tab)?;
                        let grammar_generation = self.editor.grammar_generation();
                        self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
                        (Some(restore), false)
                    }
                } else {
                    self.editor.refresh(tab)?;
                    let grammar_generation = self.editor.grammar_generation();
                    self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
                    (None, false)
                }
            } else {
                (None, false)
            };
            (
                changed,
                restored_cursor,
                applied_deltas,
                tab.buffer().metadata().path().is_some(),
            )
        };
        if changed {
            if let Some(restore) = restored_cursor {
                self.restore_views_for_document(document_id, &restore);
                self.clamp_views_for_document(document_id);
                self.set_active_cursor_offset(restore.cursor);
            } else {
                self.clamp_views_for_document(document_id);
            }
            self.clear_active_selection();
            self.sync_cursor_from_active_view();
            if applied_deltas {
                self.request_analysis(document_id);
            }
            if file_backed {
                self.git_refresh_dirty = true;
            }
        }
        Ok(changed)
    }
}

/// Updates the LSP source shadow and stamp after an undo/redo or multi-edit history step.
pub(super) fn sync_lsp_after_history_deltas(
    lsp: &mut LspIntegration,
    buffer: &TextBuffer,
    deltas: &[EditDelta],
    grammar_generation: u64,
) -> Result<(), String> {
    if deltas.len() == 1 {
        let delta = &deltas[0];
        let bytes = buffer
            .read_range(
                ByteOffset(delta.old_start_byte),
                ByteOffset(delta.new_end_byte),
            )
            .map_err(|error| format!("history replacement read failed: {error}"))?;
        let replacement = String::from_utf8(bytes)
            .map_err(|error| format!("history replacement utf8 failed: {error}"))?;
        lsp.record_incremental_edit(
            buffer.id().raw(),
            delta.old_start_byte,
            delta.old_end_byte,
            &replacement,
        );
        lsp.advance_stamp(buffer, grammar_generation)?;
        Ok(())
    } else {
        lsp.advance_stamp(buffer, grammar_generation)?;
        lsp.sync_document_text(buffer)
    }
}
