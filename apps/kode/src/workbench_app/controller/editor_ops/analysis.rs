// @author kongweiguang
#![deny(unsafe_code)]

//! Deferred editor analysis scheduling and history-step projection helpers.

use std::collections::BTreeSet;
use std::time::Instant;

use kode_buffer::{ByteOffset, TextBuffer};
use kode_core::services::{DocumentId, DocumentRegistry};

use super::super::KodeWorkbench;
use crate::workbench_app::editor::{EditDelta, EditorComposition, analysis_debounce_for_lines};

#[cfg(test)]
mod a3_edge_tests;
#[cfg(test)]
mod a3_replace_tests;
#[cfg(test)]
mod a3_session_tests;
#[cfg(test)]
mod a3_tests;
#[cfg(test)]
mod a7_tests;
#[cfg(test)]
mod analysis_tests;
use crate::workbench_app::lsp::LspIntegration;

/// Builds the first editor and language projections from the registry-owned welcome document.
pub(crate) fn refresh_initial_document(
    registry: &DocumentRegistry,
    editor: &mut EditorComposition,
    lsp: &mut LspIntegration,
) -> Result<(), String> {
    let tab = registry
        .active_document()
        .ok_or_else(|| "welcome document is unavailable".to_owned())?;
    let document_id = tab.document_id();
    let line_count = tab.buffer().line_count();
    let active_view = registry.active_view();
    let bindings: Vec<_> = active_view
        .into_iter()
        .map(|view_id| (view_id, document_id, line_count))
        .collect();
    editor.sync_views(&bindings, active_view);
    editor.replace_document(tab)?;
    lsp.refresh_stamp(tab.buffer(), editor.grammar_generation())
        .map(|_| ())
}

impl KodeWorkbench {
    /// Synchronizes per-view fold bindings and the active document with the registry.
    pub(crate) fn sync_editor_views(&mut self) {
        let active = self.registry.active_view();
        let mut bindings = Vec::new();
        for entry in self.registry.documents() {
            let document_id = entry.document_id();
            let line_count = entry.buffer().line_count();
            for view_id in self.registry.views_for_document(document_id) {
                bindings.push((view_id, document_id, line_count));
            }
        }
        self.editor.sync_views(&bindings, active);
    }

    /// Submits a debounced background snapshot job instead of reading full text on the UI thread.
    pub(crate) fn request_analysis(&mut self, document_id: DocumentId) {
        self.sync_editor_views();
        let Some(tab) = self.registry.document(document_id) else {
            return;
        };
        let debounce = analysis_debounce_for_lines(tab.buffer().line_count());
        let _ = self
            .editor
            .submit_analysis(tab, Some(debounce), Instant::now());
    }

    /// Flushes the active document's pending job immediately for tests and explicit flush hooks.
    pub(crate) fn flush_deferred_analysis(&mut self) -> bool {
        let Some(document_id) = self.registry.active_document_id() else {
            return false;
        };
        self.sync_editor_views();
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
            .filter(|entry| entry.view_count() > 0)
            .map(|entry| entry.document_id())
            .collect();
        self.editor.cancel_missing_analysis(&keep);
        self.sync_editor_views();
        let active_tab = self
            .registry
            .active_document_id()
            .and_then(|document_id| self.registry.document(document_id));
        let published = self.editor.poll_analysis(active_tab);
        self.record_analysis_issue();
        let resubmit: Vec<DocumentId> = keep
            .iter()
            .copied()
            .filter(|document_id| self.editor.document_needs_submission(*document_id))
            .collect();
        for document_id in resubmit {
            self.request_analysis(document_id);
        }
        published
    }

    /// Refreshes the active document from the cached analysis entry or queues a new job.
    pub(crate) fn refresh_active_document(&mut self) -> Result<(), String> {
        self.refresh_active_document_with_git(true)
    }

    /// Refreshes editor, LSP, and explicit Git projections after an open or view switch.
    pub(crate) fn refresh_active_document_with_git(
        &mut self,
        sync_git: bool,
    ) -> Result<(), String> {
        self.sync_editor_views();
        let Some(document_id) = self.registry.active_document_id() else {
            self.editor.clear();
            self.lsp.clear_stamp();
            return Ok(());
        };
        {
            let tab = self
                .registry
                .document(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            let debounce = analysis_debounce_for_lines(tab.buffer().line_count());
            let _ = self
                .editor
                .ensure_analysis(tab, Some(debounce), Instant::now());
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
        }
        if sync_git {
            self.schedule_git_refresh(document_id);
        } else {
            self.git_refresh_dirty = true;
        }
        Ok(())
    }

    /// Replaces the active document's analysis after encoding metadata or draft restoration.
    pub(crate) fn replace_active_document_analysis(&mut self) -> Result<(), String> {
        self.sync_editor_views();
        let Some(document_id) = self.registry.active_document_id() else {
            self.editor.clear();
            self.lsp.clear_stamp();
            return Ok(());
        };
        {
            let tab = self
                .registry
                .document(document_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            self.editor.replace_document(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
        }
        Ok(())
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
                        let revision = tab.buffer().revision().raw();
                        let content_generation = tab.buffer().source_generation().raw();
                        let line_count = tab.buffer().line_count();
                        self.editor.apply_edit_deltas(
                            document_id,
                            &deltas,
                            revision,
                            content_generation,
                            line_count,
                        );
                        let grammar_generation = self.editor.grammar_generation();
                        sync_lsp_after_history_deltas(
                            &mut self.lsp,
                            tab.buffer(),
                            &deltas,
                            grammar_generation,
                        )?;
                        (Some(restore), true)
                    } else {
                        self.editor.replace_document(tab)?;
                        let grammar_generation = self.editor.grammar_generation();
                        self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
                        (Some(restore), false)
                    }
                } else {
                    self.editor.replace_document(tab)?;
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
                let has_mc = restore.mc.is_some();
                self.restore_views_for_document(document_id, &restore);
                self.clamp_views_for_document(document_id);
                if has_mc {
                    self.clamp_multicursor_for_document(document_id);
                    let primary = self.active_view_state().offset;
                    self.set_active_cursor_offset(primary);
                } else {
                    self.sync_multicursor_after_scalar_history(document_id);
                    self.set_active_cursor_offset(restore.cursor);
                }
            } else {
                self.clamp_views_for_document(document_id);
                self.clear_active_selection();
                self.sync_multicursor_after_scalar_history(document_id);
            }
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

    /// Clamps every restored multi-cursor range for `document_id` to valid UTF-8 boundaries.
    fn clamp_multicursor_for_document(&mut self, document_id: DocumentId) {
        let Some(doc) = self.registry.document(document_id) else {
            return;
        };
        let buffer = doc.buffer();
        let doc_len = buffer.len();
        let Some(entry) = self.undo_history.get_mut(&document_id) else {
            return;
        };
        for slot in entry.multicursor.values_mut() {
            let primary_idx = slot.set.primary_idx();
            let clamped: Vec<(usize, usize)> = slot
                .set
                .selections()
                .iter()
                .map(|r| {
                    let a = crate::workbench_app::util::floor_utf8_boundary(
                        buffer,
                        (r.anchor as u64).min(doc_len),
                    )
                    .unwrap_or(0) as usize;
                    let h = crate::workbench_app::util::floor_utf8_boundary(
                        buffer,
                        (r.head as u64).min(doc_len),
                    )
                    .unwrap_or(0) as usize;
                    (a, h)
                })
                .collect();
            if !clamped.is_empty() {
                slot.set = kode_editor::multicursor::SelectionSet::from_ranges(
                    clamped,
                    primary_idx,
                );
            }
        }
    }

    /// Reconciles `SelectionSet` mirrors after a scalar undo/redo step that lacks `restore.mc`.
    ///
    /// Collapsing stale secondary carets prevents ghost carets from surviving or resurrecting
    /// across subsequent multi-cursor edits or `Alt+Click` toggles.
    fn sync_multicursor_after_scalar_history(&mut self, document_id: DocumentId) {
        let valid_views = self.registry.views_for_document(document_id);
        let Some(entry) = self.undo_history.get_mut(&document_id) else {
            return;
        };
        for view_id in valid_views {
            if let Some(slot) = entry.multicursor.get_mut(&view_id) {
                let vs = self.view_states.get(&view_id).copied().unwrap_or_default();
                let anchor = vs.selection_anchor.unwrap_or(vs.offset) as usize;
                let head = vs.offset as usize;
                slot.whole_word = false;
                slot.set = kode_editor::multicursor::SelectionSet::from_ranges(
                    vec![(anchor, head)],
                    0,
                );
            }
        }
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
