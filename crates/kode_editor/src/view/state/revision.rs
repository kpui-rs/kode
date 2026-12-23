// @author kongweiguang

//! Incremental prop reconciliation, sparse viewport measurement, and IME-context synchronization.

use super::{EditorState, projection_with_wrap, session_selection};
use crate::view::props::DocumentEdit;
use crate::{EditorProps, WrapMode};
use kode_buffer::{ByteOffset, CursorSelection};
use kpui::text::session::Selection;

impl EditorState {
    /// Updates document-derived state while retaining user folds, row identities, scroll, and selections.
    pub(in crate::view) fn update_for_props(
        &mut self,
        old_props: &EditorProps,
        new_props: &EditorProps,
    ) {
        let old_line_count = self.projection.line_count();
        let new_line_count = new_props.document.line_count();
        let mut folding = self.projection.folding().clone();
        if let Some(edit) = new_props.document_edit {
            self.projection.apply_line_splice(
                edit.old_line_start,
                edit.old_line_end,
                edit.inserted_lines,
            );
            folding.apply_edit(
                edit.old_line_start..edit.old_line_end,
                edit.inserted_lines,
                new_line_count,
            );
            remap_selection_bytes(self, edit);
            self.ime_context_base = remap_offset(self.ime_context_base, edit);
        } else {
            self.projection
                .reconcile_row_keys(&new_props.document, old_line_count);
            if new_line_count > old_line_count {
                folding.apply_edit(
                    old_line_count..old_line_count,
                    new_line_count - old_line_count,
                    new_line_count,
                );
            } else if new_line_count < old_line_count {
                folding.apply_edit(new_line_count..old_line_count, 0, new_line_count);
            }
            clamp_selections(self, new_props);
        }
        let previous = self.projection.clone();
        let mut projection =
            projection_with_wrap(&new_props.document, folding, new_props.wrap_mode);
        projection.adopt_row_keys(&previous);
        self.projection = projection;
        self.wrap_mode = new_props.wrap_mode;
        if old_props.scroll_top != new_props.scroll_top {
            self.scroll_top = new_props.scroll_top;
        }
        self.document_revision = new_props.document.revision();
        self.line_height_px = new_props.line_height_px;
        clamp_selections(self, new_props);
        self.measure_visible_projection(new_props);
    }

    /// Measures only the viewport neighborhood and rebuilds its bounded virtual row index.
    pub(in crate::view) fn measure_visible_projection(&mut self, props: &EditorProps) {
        if matches!(self.wrap_mode, WrapMode::HardNoWrap) {
            return;
        }
        let height = self.line_height_px.max(1.0);
        let estimated_row = (self.scroll_top.0 / f64::from(height)).max(0.0) as u64;
        let center = self
            .projection
            .position(estimated_row)
            .map_or(0, |position| position.physical_line);
        let viewport = (props.viewport_height_px.max(0.0) / height).ceil() as u64;
        let radius = viewport
            .saturating_add(u64::from(props.overscan_rows).saturating_mul(2))
            .saturating_add(16);
        let start = center.saturating_sub(radius / 2);
        let end = center
            .saturating_add(radius / 2)
            .saturating_add(1)
            .min(props.document.line_count());
        let _ = self.projection.measure_lines(&props.document, start..end);
        self.rebuild_index(props);
    }
}

/// Refreshes the bounded IME text window while preserving the editor's current directed selection.
pub(in crate::view) fn sync_ime_context(state: &mut EditorState, props: &EditorProps) {
    if state.text_session.preedit().is_some() {
        return;
    }
    let Ok((line, column)) = props.document.line_column(state.caret) else {
        return;
    };
    let context_start = column.saturating_sub(256);
    let Ok(window) = props.document.read_line_window(line, context_start, 512) else {
        return;
    };
    if state.text_session.text() != window.text() {
        let old_end = state.text_session.text().len();
        let _ = state.text_session.set_selection(Selection::new(0, old_end));
        state.text_session.on_external_edit(window.text());
    }
    state.ime_context_base = window.base();
    let selection = state
        .selections
        .last()
        .copied()
        .unwrap_or_else(|| CursorSelection::caret(state.caret));
    let anchor = local_boundary(
        window.text(),
        selection.anchor().0.saturating_sub(window.base().0),
    );
    let head = local_boundary(
        window.text(),
        selection.head().0.saturating_sub(window.base().0),
    );
    let _ = state
        .text_session
        .set_selection(session_selection(anchor, head));
}

fn remap_selection_bytes(state: &mut EditorState, edit: DocumentEdit) {
    for selection in &mut state.selections {
        *selection = CursorSelection::new(
            remap_offset(selection.anchor(), edit),
            remap_offset(selection.head(), edit),
        );
    }
    if state.selections.is_empty() {
        state
            .selections
            .push(CursorSelection::caret(ByteOffset(edit.byte_start.0)));
    }
    state.caret = state
        .selections
        .last()
        .map_or(ByteOffset(edit.byte_start.0), |selection| selection.head());
}

fn clamp_selections(state: &mut EditorState, props: &EditorProps) {
    for selection in &mut state.selections {
        let anchor = snap_document_offset(&props.document, selection.anchor());
        let head = snap_document_offset(&props.document, selection.head());
        *selection = CursorSelection::new(anchor, head);
    }
    if state.selections.is_empty() {
        state
            .selections
            .push(CursorSelection::caret(ByteOffset::ZERO));
    }
    state.caret = state
        .selections
        .last()
        .map_or(ByteOffset::ZERO, |selection| selection.head());
}

fn snap_document_offset(document: &super::EditorDocument, offset: ByteOffset) -> ByteOffset {
    let limit = offset.0.min(document.byte_len());
    let mut candidate = ByteOffset(limit);
    for _ in 0..4 {
        if document.source.is_boundary(candidate).unwrap_or(false) {
            return candidate;
        }
        candidate = ByteOffset(candidate.0.saturating_sub(1));
    }
    ByteOffset::ZERO
}

fn remap_offset(offset: ByteOffset, edit: DocumentEdit) -> ByteOffset {
    if offset.0 <= edit.byte_start.0 {
        return offset;
    }
    if offset.0 >= edit.byte_end.0 {
        let delta = i128::from(edit.inserted_bytes)
            - i128::from(edit.byte_end.0.saturating_sub(edit.byte_start.0));
        let mapped = i128::from(offset.0).saturating_add(delta);
        return ByteOffset(mapped.clamp(0, i128::from(u64::MAX)) as u64);
    }
    ByteOffset(edit.byte_start.0.saturating_add(edit.inserted_bytes))
}

fn local_boundary(text: &str, offset: u64) -> usize {
    let mut candidate = usize::try_from(offset)
        .unwrap_or(usize::MAX)
        .min(text.len());
    while candidate > 0 && !text.is_char_boundary(candidate) {
        candidate -= 1;
    }
    candidate
}
