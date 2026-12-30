// @author kongweiguang
#![deny(unsafe_code)]

//! Unified multi-cursor engine backed by `kode_editor::multicursor::{SelectionSet, CursorMemory}`.
//!
//! Each `(DocumentId, ViewId)` owns one authoritative `SelectionSet` and 50-step revision-guarded
//! `CursorMemory` inside `DocumentUndoState::multicursor`. `ViewCursorState` and `shell.w6`
//! extra caret/selection vectors act purely as read-only projections synchronized after each
//! mutation or selection command.

mod helpers;

pub(crate) use self::helpers::detect_buffer_uses_tabs;

use kode_buffer::{BufferError, ByteOffset, UndoTree};
use kode_editor::Language;
use kode_editor::multicursor::{
    CursorMemory, CursorSnapshot, MultiCursorCommand, MultiCursorEditOptions, SelectionSet,
};

use super::super::super::util::floor_utf8_boundary;
use super::super::KodeWorkbench;
use super::history::CursorHistoryEntry;

/// Maximum document bytes eligible for interactive multi-cursor `edit_each` operations.
const MAX_MULTICURSOR_DOC_BYTES: u64 = 2 * 1024 * 1024;

/// Authoritative multi-cursor selection set and revision-guarded cursor history for one view.
#[derive(Clone, Debug, Default)]
pub(crate) struct ViewMultiCursor {
    pub(crate) set: SelectionSet,
    pub(crate) memory: CursorMemory,
    pub(crate) whole_word: bool,
}

/// Read-only projection of a view's `SelectionSet` pushed into `shell.w6` for rendering.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MultiCursorProjection {
    pub(crate) count: usize,
    pub(crate) extra_carets: Vec<u64>,
    pub(crate) extra_selections: Vec<(u64, u64)>,
}

impl MultiCursorProjection {
    /// Projects `set` into flat rendering arrays for `emit/editor.rs`.
    #[must_use]
    pub(crate) fn from_set(set: &SelectionSet) -> Self {
        let primary_idx = set.primary_idx();
        let mut extra_carets = Vec::with_capacity(set.len().saturating_sub(1));
        let mut extra_selections = Vec::new();
        for (idx, sel) in set.selections().iter().enumerate() {
            if idx == primary_idx {
                continue;
            }
            extra_carets.push(sel.head as u64);
            if !sel.is_empty() {
                extra_selections.push((sel.start() as u64, sel.end() as u64));
            }
        }
        Self {
            count: set.len().max(1),
            extra_carets,
            extra_selections,
        }
    }

    /// Tuple representation `(count, extra_carets, extra_selections)` consumable across crate modules.
    #[must_use]
    pub(crate) fn into_tuple(self) -> (usize, Vec<u64>, Vec<(u64, u64)>) {
        (self.count.max(1), self.extra_carets, self.extra_selections)
    }
}

impl KodeWorkbench {
    /// Reconciles the active view's `SelectionSet` from `ViewCursorState` plus optional legacy
    /// `extra_carets` / `extra_selections` when external code updated them directly.
    pub(crate) fn ensure_active_selection_set(&mut self, extra_carets: &[u64], extra_selections: &[(u64, u64)]) {
        let Some(doc_id) = self.registry.active_document_id() else {
            return;
        };
        let Some(view_id) = self.registry.active_view() else {
            return;
        };
        let view = self.active_view_state();
        let doc_len = self.active_tab().map_or(0, |t| t.buffer().len()) as usize;
        let primary_anchor = view.selection_anchor.unwrap_or(view.offset) as usize;
        let primary_head = view.offset as usize;
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        let current_primary = slot.set.primary();
        let primary_matches = current_primary.anchor.min(doc_len) == primary_anchor.min(doc_len)
            && current_primary.head.min(doc_len) == primary_head.min(doc_len);
        let current_proj = MultiCursorProjection::from_set(&slot.set);
        let extras_match = current_proj.extra_carets == extra_carets
            && (extra_selections.is_empty() || current_proj.extra_selections == extra_selections);
        if primary_matches && extras_match {
            return;
        }
        let mut ranges = vec![(primary_anchor.min(doc_len), primary_head.min(doc_len))];
        for &(s, e) in extra_selections {
            ranges.push(((s as usize).min(doc_len), (e as usize).min(doc_len)));
        }
        for &c in extra_carets {
            let clamped = (c as usize).min(doc_len);
            if !ranges.iter().any(|&(s, e)| s.min(e) <= clamped && clamped <= s.max(e)) {
                ranges.push((clamped, clamped));
            }
        }
        slot.set = SelectionSet::from_ranges(ranges, 0);
        if extra_carets.is_empty() && extra_selections.is_empty() {
            slot.whole_word = false;
        }
    }

    /// Returns the read-only rendering projection for the active view's `SelectionSet`.
    #[must_use]
    pub(crate) fn active_multicursor_projection(&self) -> MultiCursorProjection {
        let Some(doc_id) = self.registry.active_document_id() else {
            return MultiCursorProjection { count: 1, ..Default::default() };
        };
        let Some(view_id) = self.registry.active_view() else {
            return MultiCursorProjection { count: 1, ..Default::default() };
        };
        self.undo_history
            .get(&doc_id)
            .and_then(|entry| entry.multicursor.get(&view_id))
            .map_or_else(
                || MultiCursorProjection { count: 1, ..Default::default() },
                |mc| MultiCursorProjection::from_set(&mc.set),
            )
    }

    /// Builds default `MultiCursorEditOptions` reflecting the active document language, EOL,
    /// indentation detection, and `tab_size`.
    #[must_use]
    pub(crate) fn multicursor_edit_options(
        &self,
        tab_width: usize,
        auto_pairs: bool,
    ) -> MultiCursorEditOptions {
        let (line_ending, language, use_tabs) = self.active_tab().map_or(
            (kode_buffer::LineEnding::Lf, None, false),
            |tab| {
                let buf = tab.buffer();
                let lang = Language::from_path(tab.display_path());
                let sample_end = buf.len().min(4096);
                let sample = buf
                    .read_range(ByteOffset::ZERO, ByteOffset(sample_end))
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
                    .unwrap_or_default();
                let use_tabs = detect_buffer_uses_tabs(&sample);
                (buf.metadata().line_ending(), lang, use_tabs)
            },
        );
        MultiCursorEditOptions::default()
            .with_line_ending(line_ending)
            .with_tab_width(tab_width.max(1))
            .with_use_tabs(use_tabs)
            .with_language(language)
            .with_auto_pairs(auto_pairs)
    }

    /// Runs `command` across every active cursor via `SelectionSet::edit_each` in one atomic
    /// undo step (using `commit_atomic_non_coalescing` when `non_coalescing` is true).
    #[allow(
        clippy::too_many_lines,
        reason = "Atomic multi-cursor transaction coordinates buffer, history, deltas, LSP, and view projections"
    )]
    pub(crate) fn apply_multicursor_command(
        &mut self,
        command: &MultiCursorCommand,
        options: &MultiCursorEditOptions,
        non_coalescing: bool,
    ) -> Result<MultiCursorProjection, String> {
        if self.active_surface_disallows_editing() {
            return Ok(self.active_multicursor_projection());
        }
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "there is no active document".to_string())?;
        let view_id = self
            .registry
            .active_view()
            .ok_or_else(|| "there is no active view".to_string())?;
        let before_offset = self.active_view_state().offset;
        let before_views = self.capture_views_for_document(doc_id);
        let text = {
            let tab = self
                .active_tab()
                .ok_or_else(|| "no active document".to_string())?;
            if tab.buffer().len() > MAX_MULTICURSOR_DOC_BYTES {
                return Err("document exceeds 2 MiB multi-cursor edit limit".to_string());
            }
            tab.buffer()
                .read_text()
                .map_err(|e| format!("read failed: {e}"))?
        };
        let resolved_cmd = helpers::resolve_comment_command(
            command,
            options,
            self.active_tab().map(|t| t.display_path()),
        );
        let effective_cmd = resolved_cmd.as_ref().unwrap_or(command);
        let (outcome, before_mc) = {
            let entry = self.undo_history.entry(doc_id).or_default();
            let slot = entry.multicursor.entry(view_id).or_default();
            let before_mc = slot.set.snapshot();
            let outcome = slot.set.edit_each(&text, effective_cmd, options);
            (outcome, before_mc)
        };
        if outcome.edits.is_empty() {
            let proj = self.sync_active_primary_from_mc(doc_id, view_id);
            return Ok(proj);
        }
        let first_start = outcome.edits.first().map_or(0, |e| e.start as u64);
        let last_old_end = outcome.edits.last().map_or(0, |e| e.end as u64);
        let delta_bytes = outcome.text.len() as i64 - text.len() as i64;
        let last_new_end = (last_old_end as i64 + delta_bytes).max(0) as u64;
        let (file_backed, prev_depth, reset_history, deltas) = {
            let tab = self
                .registry
                .document_mut(doc_id)
                .ok_or_else(|| "active document state is unavailable".to_string())?;
            let buffer = tab.buffer_mut();
            let tx = outcome.to_buffer_transaction(buffer.revision());
            let mut deltas = crate::workbench_app::editor::deltas_for_edits(buffer, tx.edits());
            let entry = self.undo_history.entry(doc_id).or_default();
            let prev_depth = entry.tree.undo_depth();
            let mut reset_history = false;
            let apply_res = if non_coalescing {
                entry.seal_merge();
                entry.tree.commit_atomic_non_coalescing(buffer, tx)
            } else {
                entry.tree.apply(buffer, tx)
            };
            match apply_res {
                Ok(()) => {}
                Err(BufferError::StaleHistory) => {
                    let mut fresh = UndoTree::new();
                    let retry_tx = outcome.to_buffer_transaction(buffer.revision());
                    fresh
                        .commit_atomic_non_coalescing(buffer, retry_tx)
                        .map_err(|e| format!("multi-cursor edit rejected: {e}"))?;
                    entry.tree = fresh;
                    reset_history = true;
                }
                Err(e) => return Err(format!("multi-cursor edit rejected: {e}")),
            }
            if let Some(last) = deltas.last_mut() {
                last.new_total_lines = buffer.line_count();
            }
            let revision = buffer.revision().raw();
            let content_generation = buffer.source_generation().raw();
            let line_count = buffer.line_count();
            self.editor.apply_edit_deltas(
                doc_id,
                &deltas,
                revision,
                content_generation,
                line_count,
            );
            for edit in outcome.edits.iter().rev() {
                self.lsp.record_incremental_edit(
                    buffer.id().raw(),
                    edit.start as u64,
                    edit.end as u64,
                    &edit.replacement,
                );
            }
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.advance_stamp(buffer, grammar_generation)?;
            let file_backed = buffer.metadata().path().is_some();
            (file_backed, prev_depth, reset_history, deltas)
        };
        let proj = self.sync_active_primary_from_mc(doc_id, view_id);
        let after_offset = self.active_view_state().offset;
        let after_views = self.capture_views_for_document(doc_id);
        if let Some(entry) = self.undo_history.get_mut(&doc_id) {
            entry.record_grouped_edit(first_start, last_old_end, "");
            entry.record_transition(
                prev_depth,
                reset_history,
                CursorHistoryEntry {
                    before_cursor: before_offset,
                    after_cursor: after_offset,
                    edit_start: first_start,
                    edit_old_end: last_old_end,
                    edit_new_end: last_new_end,
                    deltas,
                    before_views,
                    after_views,
                    before_mc: Some((view_id, before_mc)),
                    after_mc: Some((view_id, outcome.after)),
                },
            );
        }
        self.request_analysis(doc_id);
        if file_backed {
            self.git_refresh_dirty = true;
        }
        Ok(proj)
    }

    /// `Ctrl+D` / `Alt+J`: selects the word at caret (`whole_word = true`), or adds the next
    /// occurrence as a full selected range in `SelectionSet`.
    pub(crate) fn add_next_occurrence_mc(&mut self) -> Result<(bool, MultiCursorProjection), String> {
        let (doc_id, view_id, rev, text) = self.active_mc_doc_context()?;
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        let snap = slot.set.snapshot();
        let primary = slot.set.primary();
        let added = if primary.is_empty() {
            let (ws, we) = kode_editor::editing_helpers::word_bounds_at(&text, primary.head);
            if ws < we {
                slot.memory.record(snap, rev);
                slot.set = SelectionSet::from_ranges(vec![(ws, we)], 0);
                slot.whole_word = true;
                true
            } else {
                false
            }
        } else {
            slot.memory.record(snap, rev);
            slot.set.add_next_occurrence(&text, slot.whole_word).is_some()
        };
        let proj = self.sync_active_primary_from_mc(doc_id, view_id);
        Ok((added, proj))
    }

    /// `Ctrl+Shift+L`: selects every matching occurrence (respecting `whole_word`) in `SelectionSet`.
    pub(crate) fn select_all_occurrences_mc(&mut self) -> Result<(usize, MultiCursorProjection), String> {
        let (doc_id, view_id, rev, text) = self.active_mc_doc_context()?;
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        let snap = slot.set.snapshot();
        let whole_word = if slot.set.primary().is_empty() {
            true
        } else {
            slot.whole_word
        };
        slot.memory.record(snap, rev);
        let (count, _capped) = slot.set.select_all_occurrences_with_word(&text, whole_word);
        if count > 0 {
            slot.whole_word = whole_word;
        }
        let proj = self.sync_active_primary_from_mc(doc_id, view_id);
        Ok((count, proj))
    }

    /// `Ctrl+Alt+Up/Down`: adds a vertical caret above or below preserving display column.
    pub(crate) fn add_cursor_vertically_mc(
        &mut self,
        down: bool,
        tab_width: usize,
    ) -> Result<(bool, MultiCursorProjection), String> {
        let (doc_id, view_id, rev, text) = self.active_mc_doc_context()?;
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        slot.memory.record(slot.set.snapshot(), rev);
        let added = slot.set.add_cursor_vertically(&text, down, tab_width.max(1));
        let proj = self.sync_active_primary_from_mc(doc_id, view_id);
        Ok((added, proj))
    }

    /// `Shift+Alt+I`: places a caret at the end of every line spanned by active selections.
    pub(crate) fn add_cursors_to_line_ends_mc(&mut self) -> Result<(usize, MultiCursorProjection), String> {
        let (doc_id, view_id, rev, text) = self.active_mc_doc_context()?;
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        slot.memory.record(slot.set.snapshot(), rev);
        let count = slot.set.add_cursors_to_line_ends(&text);
        let proj = self.sync_active_primary_from_mc(doc_id, view_id);
        Ok((count, proj))
    }

    /// `Alt+Click`: toggles a cursor at `byte_offset` inside the authoritative `SelectionSet`.
    ///
    /// Wired from `input/editor/pointer/session.rs` at Gate 2 after DD-07 lands.
    pub(crate) fn toggle_cursor_mc(&mut self, byte_offset: u64) -> Result<MultiCursorProjection, String> {
        let (doc_id, view_id, rev, _) = self.active_mc_doc_context()?;
        let doc_len = self.active_tab().map_or(0, |t| t.buffer().len());
        let safe = self
            .active_tab()
            .and_then(|t| floor_utf8_boundary(t.buffer(), byte_offset.min(doc_len)))
            .unwrap_or(0);
        let target = usize::try_from(safe).unwrap_or(0);
        let entry = self.undo_history.entry(doc_id).or_default();
        let slot = entry.multicursor.entry(view_id).or_default();
        let prev_primary = (slot.set.primary().anchor, slot.set.primary().head);
        slot.memory.record(slot.set.snapshot(), rev);
        let already_present = slot.set.selections().iter().any(|r| r.start() <= target && target <= r.end());
        let _ = slot.set.toggle_cursor(target);
        // Preserve the existing primary caret when adding a secondary caret via Alt+Click.
        if !already_present {
            let ranges: Vec<(usize, usize)> = slot.set.selections().iter().map(|r| (r.anchor, r.head)).collect();
            let primary_idx = ranges.iter().position(|&r| r == prev_primary).unwrap_or(0);
            slot.set = SelectionSet::from_ranges(ranges, primary_idx);
        }
        Ok(self.sync_active_primary_from_mc(doc_id, view_id))
    }

    /// `Ctrl+U`: steps backward in the 50-step revision-guarded `CursorMemory`.
    pub(crate) fn undo_cursor_mc(&mut self) -> Option<MultiCursorProjection> {
        let (doc_id, view_id, rev, _) = self.active_mc_doc_context().ok()?;
        let entry = self.undo_history.get_mut(&doc_id)?;
        let slot = entry.multicursor.get_mut(&view_id)?;
        let restored: CursorSnapshot = slot.memory.undo(slot.set.snapshot(), rev)?;
        slot.set.restore(restored);
        Some(self.sync_active_primary_from_mc(doc_id, view_id))
    }

    /// `Esc`: collapses secondary cursors to the primary selection and clears `whole_word`.
    pub(crate) fn collapse_multicursor_mc(&mut self) -> MultiCursorProjection {
        let (Some(doc_id), Some(view_id)) = (
            self.registry.active_document_id(),
            self.registry.active_view(),
        ) else {
            return MultiCursorProjection { count: 1, ..Default::default() };
        };
        if let Some(entry) = self.undo_history.get_mut(&doc_id)
            && let Some(slot) = entry.multicursor.get_mut(&view_id)
        {
            slot.whole_word = false;
            let _ = slot.set.collapse_to_primary();
        }
        self.sync_active_primary_from_mc(doc_id, view_id)
    }

    /// Copies or cuts all active multi-cursor selections joined with `\n`.
    pub(crate) fn copy_multicursor_text(&self) -> Option<String> {
        let doc_id = self.registry.active_document_id()?;
        let view_id = self.registry.active_view()?;
        let tab = self.active_tab()?;
        let text = tab.buffer().read_text().ok()?;
        let slot = self.undo_history.get(&doc_id)?.multicursor.get(&view_id)?;
        let mut parts = Vec::with_capacity(slot.set.len());
        for sel in slot.set.selections() {
            if !sel.is_empty()
                && let Some(slice) = text.get(sel.start()..sel.end())
            {
                parts.push(slice.to_owned());
            }
        }
        if parts.is_empty() {
            return None;
        }
        Some(parts.join("\n"))
    }

    fn active_mc_doc_context(&self) -> Result<(kode_core::services::DocumentId, kode_core::services::ViewId, u64, String), String> {
        let doc_id = self
            .registry
            .active_document_id()
            .ok_or_else(|| "no active document".to_string())?;
        let view_id = self
            .registry
            .active_view()
            .ok_or_else(|| "no active view".to_string())?;
        let tab = self
            .active_tab()
            .ok_or_else(|| "no active document".to_string())?;
        let buf = tab.buffer();
        if buf.len() > MAX_MULTICURSOR_DOC_BYTES {
            return Err("document exceeds 2 MiB multi-cursor limit".to_string());
        }
        let rev = buf.revision().raw();
        let text = buf.read_text().map_err(|e| format!("read failed: {e}"))?;
        Ok((doc_id, view_id, rev, text))
    }

    fn sync_active_primary_from_mc(
        &mut self,
        doc_id: kode_core::services::DocumentId,
        view_id: kode_core::services::ViewId,
    ) -> MultiCursorProjection {
        let (primary, proj) = self
            .undo_history
            .get(&doc_id)
            .and_then(|e| e.multicursor.get(&view_id))
            .map_or_else(
                || (None, MultiCursorProjection { count: 1, ..Default::default() }),
                |mc| (Some(mc.set.primary()), MultiCursorProjection::from_set(&mc.set)),
            );
        if let Some(p) = primary {
            let mut vs = self.view_states.get(&view_id).copied().unwrap_or_default();
            vs.offset = p.head as u64;
            vs.selection_anchor = (!p.is_empty()).then_some(p.anchor as u64);
            self.view_states.insert(view_id, vs);
            self.set_active_cursor_offset_inner(p.head as u64, None);
        }
        proj
    }
}
