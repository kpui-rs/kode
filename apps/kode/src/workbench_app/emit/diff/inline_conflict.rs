// @author kongweiguang
#![deny(unsafe_code)]

//! Inline editor conflict marker detection, UndoTree-friendly edit synthesis, and 4-button strip.
//!
//! Resolves `<<<<<<<` / `=======` / `>>>>>>>` spans into exact `(start_byte, end_byte, replacement)`
//! edits so callers apply them through the buffer's `UndoTree` as a single undoable transaction.

#[cfg(test)]
use kode_git::{InlineConflictSpan, find_inline_conflicts};
#[cfg(test)]
use kode_git::MergeConflictAction;
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::merge_3pane::emit_inline_conflict_strip;
use crate::workbench_app::emit::common::RenderContext;
#[cfg(test)]
use crate::workbench_app::model::EditorLineView;

/// Visual role of a visible editor line belonging to an inline Git conflict block.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineConflictLineRole {
    /// Marker line (`<<<<<<<`, `=======`, or `>>>>>>>`).
    Marker,
    /// Line inside the `Current` (`HEAD`) hunk.
    Current,
    /// Line inside the `Incoming` hunk.
    Incoming,
}

/// Per-line inline conflict metadata derived from visible editor rows.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisibleConflictRow {
    pub(crate) role: InlineConflictLineRole,
    /// Present only on the `<<<<<<<` header line, carrying the 0-based conflict block index.
    pub(crate) header_block_index: Option<usize>,
}

/// Classifies visible lines inside inline conflict blocks (`<<<<<<<` / `=======` / `>>>>>>>`).
///
/// Fast-paths normal files by returning an empty `Vec` immediately when no conflict marker
/// appears among the visible rows.
#[cfg(test)]
#[must_use]
pub(crate) fn classify_visible_conflict_lines(
    lines: &[EditorLineView],
) -> Vec<Option<VisibleConflictRow>> {
    let has_marker = lines.iter().any(|l| {
        l.text.starts_with("<<<<<<<")
            || l.text.starts_with("=======")
            || l.text.starts_with(">>>>>>>")
    });
    if !has_marker {
        return Vec::new();
    }
    let mut out = vec![None; lines.len()];
    let mut in_current = false;
    let mut in_incoming = false;
    let mut block_index = 0_usize;
    for (idx, line) in lines.iter().enumerate() {
        if line.text.starts_with("<<<<<<<") {
            out[idx] = Some(VisibleConflictRow {
                role: InlineConflictLineRole::Marker,
                header_block_index: Some(block_index),
            });
            block_index += 1;
            in_current = true;
            in_incoming = false;
        } else if line.text.starts_with("=======") && in_current {
            out[idx] = Some(VisibleConflictRow {
                role: InlineConflictLineRole::Marker,
                header_block_index: None,
            });
            in_current = false;
            in_incoming = true;
        } else if line.text.starts_with(">>>>>>>") && (in_current || in_incoming) {
            out[idx] = Some(VisibleConflictRow {
                role: InlineConflictLineRole::Marker,
                header_block_index: None,
            });
            in_current = false;
            in_incoming = false;
        } else if in_current {
            out[idx] = Some(VisibleConflictRow {
                role: InlineConflictLineRole::Current,
                header_block_index: None,
            });
        } else if in_incoming {
            out[idx] = Some(VisibleConflictRow {
                role: InlineConflictLineRole::Incoming,
                header_block_index: None,
            });
        }
    }
    out
}

/// Packs `(block_index, action_code)` into one `Route<u64>` payload (`0=cur, 1=inc, 2=both, 3=compare`).
#[cfg(test)]
#[must_use]
pub(crate) const fn pack_inline_conflict_action(block_index: usize, action_code: u64) -> u64 {
    ((block_index as u64) << 2) | (action_code & 0b11)
}

/// Unpacks `(block_index, action_code)` produced by `pack_inline_conflict_action`.
#[cfg(test)]
#[must_use]
pub(crate) const fn unpack_inline_conflict_action(packed: u64) -> (usize, u64) {
    ((packed >> 2) as usize, packed & 0b11)
}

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
/// Delegates to the shared diff3-aware `controller::git_commit::conflict` resolver so both
/// inline paths preserve surrounding line endings and discard diff3 base sections cleanly.
#[cfg(test)]
#[must_use]
pub(crate) fn resolve_inline_conflict_edit(
    text: &str,
    span_index: usize,
    action: MergeConflictAction,
) -> Option<InlineConflictReplacement> {
    use crate::workbench_app::controller::git_commit::conflict::{
        ConflictChoice, resolve_conflict_edit,
    };
    if let Some(choice) = match action {
        MergeConflictAction::AcceptCurrent => Some(ConflictChoice::Current),
        MergeConflictAction::AcceptIncoming => Some(ConflictChoice::Incoming),
        MergeConflictAction::AcceptBoth {
            current_first: true,
        } => Some(ConflictChoice::Both),
        _ => None,
    } {
        let edit = resolve_conflict_edit(text, span_index, choice)?;
        return Some(InlineConflictReplacement {
            start_byte: edit.start_byte,
            end_byte: edit.end_byte,
            replacement: edit.replacement,
        });
    }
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
        MergeConflictAction::AcceptBoth {
            current_first: false,
        } => format!("{theirs}{ours}"),
        MergeConflictAction::Ignore => String::new(),
        _ => return None,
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
