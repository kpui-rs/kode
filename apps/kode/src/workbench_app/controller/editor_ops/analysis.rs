// @author kongweiguang
#![deny(unsafe_code)]

//! Deferred editor analysis scheduling and history-step projection helpers.

use std::time::Instant;

use kode_buffer::{ByteOffset, TextBuffer};
use kode_core::services::DocumentId;

use super::super::KodeWorkbench;
use crate::workbench_app::editor::{ANALYSIS_DEBOUNCE, EditDelta};
use crate::workbench_app::lsp::LspIntegration;

impl KodeWorkbench {
    /// Unified deferred full-rebuild entry point that A2 can swap to a background worker.
    pub(crate) fn request_analysis(&mut self, document_id: DocumentId) {
        self.editor
            .schedule_analysis(document_id, Instant::now(), ANALYSIS_DEBOUNCE);
        self.notify_wake();
    }

    /// Forces any pending deferred analysis to run now for tests and explicit flush hooks.
    pub(crate) fn flush_deferred_analysis(&mut self) -> bool {
        let Some(document_id) = self.editor.take_pending_analysis() else {
            return false;
        };
        self.rebuild_analysis(document_id)
    }

    /// Runs deferred analysis once its debounce timer elapsed on an idle tick.
    pub(crate) fn poll_deferred_analysis(&mut self, now: Instant) -> bool {
        let Some(document_id) = self.editor.take_due_analysis(now) else {
            return false;
        };
        self.rebuild_analysis(document_id)
    }

    /// Rebuilds folding and outline without constructing unused driver snapshots.
    fn rebuild_analysis(&mut self, document_id: DocumentId) -> bool {
        if self.registry.active_document_id() != Some(document_id) {
            return false;
        }
        let Some(tab) = self.registry.document(document_id) else {
            return false;
        };
        self.editor.rebuild_analysis(tab).is_ok()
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
