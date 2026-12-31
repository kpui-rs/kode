// @author kongweiguang
#![deny(unsafe_code)]

//! Save-time editor normalization (`editor.trimTrailingWhitespaceOnSave` and
//! `editor.insertFinalNewline`) applied as a single undoable edit before writing to disk.

use kode_buffer::{ByteOffset, EditTransaction, LineEnding};
use kode_core::services::DocumentId;
use kode_editor::edit_core::ensure_final_newline;
use kode_editor::editing_ops::trim_trailing_whitespace;

use super::super::super::KodeWorkbench;
use super::super::history::minimal_byte_diff;

/// Safety cap skipping whole-document save normalization for files larger than `2 MiB`.
const MAX_SAVE_NORM_DOC_BYTES: u64 = 2 * 1024 * 1024;

/// Controller-resident policy controlling pre-save whitespace and EOF newline normalization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SaveActionsPolicy {
    pub(crate) trim_trailing_whitespace: bool,
    pub(crate) insert_final_newline: bool,
}

impl SaveActionsPolicy {
    /// Returns whether at least one pre-save text normalization rule is enabled.
    #[must_use]
    pub(crate) const fn any_enabled(self) -> bool {
        self.trim_trailing_whitespace || self.insert_final_newline
    }
}

/// Computes the normalized document text when `policy` modifies `before`.
///
/// Preserves the dominant line ending (`CRLF` if present in `before` or signaled by buffer
/// metadata, otherwise `LF`). Returns `None` when nothing changes so callers perform zero
/// buffer mutations and leave the revision unchanged.
#[must_use]
pub(crate) fn normalize_text_for_save(
    before: &str,
    line_ending: LineEnding,
    policy: SaveActionsPolicy,
) -> Option<String> {
    if !policy.any_enabled() || before.is_empty() {
        return None;
    }
    let eol = if before.contains("\r\n") || line_ending == LineEnding::CrLf {
        "\r\n"
    } else {
        "\n"
    };
    let mut next = if policy.trim_trailing_whitespace {
        trim_trailing_whitespace(before)
    } else {
        before.to_owned()
    };
    if policy.insert_final_newline && !next.is_empty() {
        next = ensure_final_newline(&next, eol);
    }
    (next != before).then_some(next)
}

/// Maps `prev_caret` from `before` into `after`, clamping cleanly onto a UTF-8 char boundary.
///
/// Keeps the caret on the exact same character when earlier lines shrink from trailing whitespace
/// removal, clamps a caret sitting inside trimmed whitespace to that line's new end, and keeps
/// an EOF caret before a newly inserted final newline.
#[must_use]
pub(crate) fn map_caret_after_save_normalization(
    before: &str,
    after: &str,
    prev_caret: usize,
    trim_ws: bool,
) -> usize {
    let clamped_prev = clamp_char_boundary(before, prev_caret);
    if !trim_ws {
        return clamp_char_boundary(after, clamped_prev);
    }
    let mut in_pos = 0_usize;
    let mut out_pos = 0_usize;
    for raw in before.split('\n') {
        let raw_len = raw.len();
        let raw_end = in_pos + raw_len;
        let (body, cr_len) = match raw.strip_suffix('\r') {
            Some(stripped) => (stripped, 1_usize),
            None => (raw, 0_usize),
        };
        let trimmed_len = body.trim_end_matches([' ', '\t']).len();
        if clamped_prev >= in_pos && clamped_prev <= in_pos + body.len() {
            let col = (clamped_prev - in_pos).min(trimmed_len);
            return clamp_char_boundary(after, out_pos + col);
        }
        if clamped_prev > in_pos + body.len() && clamped_prev <= raw_end {
            let cr_offset = clamped_prev - (in_pos + body.len());
            return clamp_char_boundary(after, out_pos + trimmed_len + cr_offset);
        }
        out_pos += trimmed_len + cr_len;
        in_pos = raw_end;
        if in_pos < before.len() {
            in_pos += 1;
            out_pos += 1;
        }
    }
    clamp_char_boundary(after, clamped_prev)
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut safe = offset.min(text.len());
    while safe > 0 && !text.is_char_boundary(safe) {
        safe -= 1;
    }
    safe
}

impl KodeWorkbench {
    /// Updates the live pre-save normalization policy synchronized from Settings.
    pub(crate) fn set_save_actions_policy(&mut self, policy: SaveActionsPolicy) {
        self.w8.save_actions = policy;
    }

    /// Returns the active pre-save normalization policy.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn save_actions_policy(&self) -> SaveActionsPolicy {
        self.w8.save_actions
    }

    /// Applies enabled save-time normalizations to `doc_id` as one undoable buffer transaction.
    ///
    /// Returns `Ok(true)` only when the buffer text actually changed.
    pub(crate) fn normalize_document_for_save(&mut self, doc_id: DocumentId) -> Result<bool, String> {
        let policy = self.w8.save_actions;
        if !policy.any_enabled() {
            return Ok(false);
        }
        let Some((before, line_ending)) = self.registry.document(doc_id).and_then(|tab| {
            let buf = tab.buffer();
            if buf.is_empty()
                || buf.len() > MAX_SAVE_NORM_DOC_BYTES
                || buf.metadata().path().is_none()
            {
                return None;
            }
            let text = buf.read_text().ok()?;
            Some((text, buf.metadata().line_ending()))
        }) else {
            return Ok(false);
        };
        let Some(after) = normalize_text_for_save(&before, line_ending, policy) else {
            return Ok(false);
        };
        let (ds, de, inserted) = minimal_byte_diff(&before, &after);
        if self.registry.active_document_id() == Some(doc_id) {
            let prev_caret = self.active_view_state().offset as usize;
            let mapped = map_caret_after_save_normalization(
                &before,
                &after,
                prev_caret,
                policy.trim_trailing_whitespace,
            );
            self.apply_tracked_edit_with_cursor(
                ByteOffset(ds),
                ByteOffset(de),
                inserted,
                true,
                Some(mapped as u64),
            )?;
            return Ok(true);
        }
        let (doc_views, new_len) = {
            let tab = self
                .registry
                .document_mut(doc_id)
                .ok_or_else(|| "document state is unavailable for save normalization".to_owned())?;
            let buffer = tab.buffer_mut();
            let tx = EditTransaction::single(
                buffer.revision(),
                ByteOffset(ds),
                ByteOffset(de),
                inserted,
            );
            let entry = self.undo_history.entry(doc_id).or_default();
            entry.apply_external_transaction(buffer, tx)?;
            self.editor.note_document_identity(
                doc_id,
                buffer.revision().raw(),
                buffer.source_generation().raw(),
                buffer.line_count(),
            );
            let _ = self.lsp.refresh_stamp(buffer, self.editor.grammar_generation());
            let new_len = buffer.len();
            let views = self.registry.views_for_document(doc_id);
            (views, new_len)
        };
        for view_id in doc_views {
            if let Some(st) = self.view_states.get_mut(&view_id) {
                st.offset = st.offset.min(new_len);
                st.selection_anchor = st.selection_anchor.map(|a| a.min(new_len));
            }
        }
        Ok(true)
    }
}
