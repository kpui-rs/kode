// @author kongweiguang
#![deny(unsafe_code)]

//! Inline editor conflict marker detection, UndoTree-friendly edit synthesis, and 4-button strip.
//!
//! Resolves `<<<<<<<` / `=======` / `>>>>>>>` spans into exact `(start_byte, end_byte, replacement)`
//! edits so callers apply them through the buffer's `UndoTree` as a single undoable transaction.

#[cfg(test)]
use kode_git::{InlineConflictSpan, MergeConflictAction, find_inline_conflicts};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::merge_3pane::emit_inline_conflict_strip;
use crate::workbench_app::emit::common::RenderContext;

/// Computed single-transaction replacement resolving one inline Git conflict block.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InlineConflictReplacement {
    /// Byte offset of the `<<<<<<<` marker line start in the source buffer.
    pub(crate) start_byte: usize,
    /// Exclusive byte offset after the `>>>>>>>` marker line (including its newline when present).
    pub(crate) end_byte: usize,
    /// Replacement text chosen by the user (`Current`, `Incoming`, or `Both`).
    pub(crate) replacement: String,
}

/// Scans `text` for inline conflict marker blocks (`<<<<<<<` / `=======` / `>>>>>>>`).
#[cfg(test)]
#[must_use]
pub(crate) fn find_conflict_blocks(text: &str) -> Vec<InlineConflictSpan> {
    find_inline_conflicts(text)
}

/// Computes an exact byte-range edit resolving conflict block `span_index` for `action`.
///
/// Preserves the surrounding line endings and produces a single replacement slice suitable for
/// pushing through `UndoTree` so one `Ctrl+Z` restores the original conflict markers verbatim.
#[cfg(test)]
#[must_use]
pub(crate) fn resolve_inline_conflict_edit(
    text: &str,
    span_index: usize,
    action: MergeConflictAction,
) -> Option<InlineConflictReplacement> {
    let spans = find_inline_conflicts(text);
    let span = spans.get(span_index)?;
    let line_ranges = split_line_byte_ranges(text);
    let start_byte = line_ranges.get(span.start_line)?.0;
    let end_byte = line_ranges.get(span.end_line)?.1;
    let ours_start = line_ranges.get(span.start_line + 1)?.0;
    let ours_end = line_ranges.get(span.separator_line)?.0;
    let theirs_start = line_ranges.get(span.separator_line + 1)?.0;
    let theirs_end = line_ranges.get(span.end_line)?.0;
    let ours = &text[ours_start..ours_end];
    let theirs = &text[theirs_start..theirs_end];
    let replacement = match action {
        MergeConflictAction::AcceptCurrent => ours.to_owned(),
        MergeConflictAction::AcceptIncoming => theirs.to_owned(),
        MergeConflictAction::AcceptBoth {
            current_first: true,
        } => format!("{ours}{theirs}"),
        MergeConflictAction::AcceptBoth {
            current_first: false,
        } => format!("{theirs}{ours}"),
        MergeConflictAction::Ignore => String::new(),
    };
    Some(InlineConflictReplacement {
        start_byte,
        end_byte,
        replacement,
    })
}

/// Applies an inline conflict replacement directly to a `String` for Undo/Redo testing.
#[cfg(test)]
pub(crate) fn apply_conflict_replacement(
    text: &str,
    edit: &InlineConflictReplacement,
) -> String {
    let mut out = String::with_capacity(text.len() + edit.replacement.len());
    out.push_str(&text[..edit.start_byte]);
    out.push_str(&edit.replacement);
    out.push_str(&text[edit.end_byte..]);
    out
}

/// Emits the tinted 4-button action strip above one inline editor conflict block.
///
/// Button order: `Accept Current`, `Accept Incoming`, `Accept Both`, `3-Pane Merge`.
pub(crate) fn emit_editor_inline_conflict_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    unresolved_count: usize,
    actions: [Option<BoundAction>; 4],
) {
    emit_inline_conflict_strip(writer, context, node, unresolved_count, actions);
}

/// Returns `(start_byte, end_byte)` for every line, retaining trailing `\n` / `\r\n`.
#[cfg(test)]
fn split_line_byte_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0_usize;
    for (idx, _) in text.match_indices('\n') {
        let end = idx + 1;
        out.push((start, end));
        start = end;
    }
    if start < text.len() {
        out.push((start, text.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "before\n<<<<<<< HEAD\nours line\n=======\ntheirs line\n>>>>>>> topic\nafter\n";

    #[test]
    fn inline_conflict_accept_current_incoming_both_and_undo_exactness() {
        let blocks = find_conflict_blocks(SAMPLE);
        assert_eq!(blocks.len(), 1);

        let cur = resolve_inline_conflict_edit(SAMPLE, 0, MergeConflictAction::AcceptCurrent)
            .unwrap_or_else(|| panic!("expected edit"));
        assert_eq!(
            apply_conflict_replacement(SAMPLE, &cur),
            "before\nours line\nafter\n"
        );

        let inc = resolve_inline_conflict_edit(SAMPLE, 0, MergeConflictAction::AcceptIncoming)
            .unwrap_or_else(|| panic!("expected edit"));
        assert_eq!(
            apply_conflict_replacement(SAMPLE, &inc),
            "before\ntheirs line\nafter\n"
        );

        let both = resolve_inline_conflict_edit(
            SAMPLE,
            0,
            MergeConflictAction::AcceptBoth { current_first: true },
        )
        .unwrap_or_else(|| panic!("expected edit"));
        assert_eq!(
            apply_conflict_replacement(SAMPLE, &both),
            "before\nours line\ntheirs line\nafter\n"
        );

        // UndoTree integration: applying via kode_buffer::undo::UndoTree restores markers verbatim.
        let mut buffer = kode_buffer::TextBuffer::new_with_id(
            SAMPLE,
            kode_buffer::DocumentId::new(1),
        )
        .unwrap_or_else(|e| panic!("new_with_id: {e}"));
        let mut undo = kode_buffer::undo::UndoTree::new();
        let tx = kode_buffer::EditTransaction::new(
            buffer.revision(),
            vec![kode_buffer::Edit::new(
                kode_buffer::ByteOffset(cur.start_byte as u64),
                kode_buffer::ByteOffset(cur.end_byte as u64),
                cur.replacement.as_str(),
            )],
            None,
            None,
        );
        undo.apply(&mut buffer, tx).unwrap_or_else(|e| panic!("apply: {e}"));
        assert_eq!(buffer.read_text().as_deref(), Ok("before\nours line\nafter\n"));
        assert!(undo.undo(&mut buffer).unwrap_or_else(|e| panic!("undo: {e}")));
        assert_eq!(buffer.read_text().as_deref(), Ok(SAMPLE));
        assert!(undo.redo(&mut buffer).unwrap_or_else(|e| panic!("redo: {e}")));
        assert_eq!(buffer.read_text().as_deref(), Ok("before\nours line\nafter\n"));
    }
}
