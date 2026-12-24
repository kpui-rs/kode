// @author kongweiguang

//! Shared view-anchor transform that remaps cursor, selection, scroll, and viewport
//! anchors across document edits for multiple independent views over one document.
//!
//! Each view keeps its own `ViewAnchor` snapshot. When the shared document applies an
//! edit (insert / delete / replace), every view calls `ViewAnchor::remap` with the
//! edit's byte range and inserted length. Offsets before the edit stay put, offsets
//! after it shift by the byte delta, and offsets inside a replaced range collapse to
//! the replacement edge chosen by the anchor's affinity.

use kode_buffer::ByteOffset;

/// Affinity used when an anchor falls inside a replaced or deleted byte range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnchorAffinity {
    /// Anchor stays at the start of the replaced range.
    #[default]
    Start,
    /// Anchor moves to the end of the inserted replacement text.
    End,
}

/// One view's persistent positions that must survive document edits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewAnchor {
    /// Primary caret byte offset.
    pub caret: ByteOffset,
    /// Vertical scroll coordinate in logical pixels.
    pub scroll_top_px: f64,
    /// Horizontal scroll coordinate in logical pixels.
    pub horizontal_scroll_px: f64,
    /// First visible physical line.
    pub viewport_line: u64,
}

/// One directed selection endpoint pair with independent affinities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionAnchor {
    /// Fixed end of the selection.
    pub anchor: ByteOffset,
    /// Active end of the selection.
    pub head: ByteOffset,
    /// Affinity applied to the anchor when it falls inside an edit.
    pub anchor_affinity: AnchorAffinity,
    /// Affinity applied to the head when it falls inside an edit.
    pub head_affinity: AnchorAffinity,
}

/// A verified document edit description used to remap anchors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorEdit {
    /// Inclusive byte offset where the edit begins.
    pub byte_start: ByteOffset,
    /// Exclusive byte offset where the old content ended.
    pub byte_end: ByteOffset,
    /// Number of bytes inserted by the edit.
    pub inserted_bytes: u64,
    /// Number of physical lines removed by the edit.
    pub removed_lines: u64,
    /// Number of physical lines inserted by the edit.
    pub inserted_lines: u64,
}

impl AnchorEdit {
    /// Creates a pure insertion edit at `byte_start`.
    #[must_use]
    pub const fn insertion(at: ByteOffset, inserted_bytes: u64, inserted_lines: u64) -> Self {
        Self {
            byte_start: at,
            byte_end: at,
            inserted_bytes,
            removed_lines: 0,
            inserted_lines,
        }
    }

    /// Creates a pure deletion edit over `[byte_start, byte_end)`.
    #[must_use]
    pub const fn deletion(
        byte_start: ByteOffset,
        byte_end: ByteOffset,
        removed_lines: u64,
    ) -> Self {
        Self {
            byte_start,
            byte_end,
            inserted_bytes: 0,
            removed_lines,
            inserted_lines: 0,
        }
    }

    /// Creates a replace edit over `[byte_start, byte_end)` with new content.
    #[must_use]
    pub const fn replace(
        byte_start: ByteOffset,
        byte_end: ByteOffset,
        inserted_bytes: u64,
        removed_lines: u64,
        inserted_lines: u64,
    ) -> Self {
        Self {
            byte_start,
            byte_end,
            inserted_bytes,
            removed_lines,
            inserted_lines,
        }
    }

    /// Returns the signed byte delta applied to offsets after the edit.
    #[must_use]
    pub fn byte_delta(&self) -> i128 {
        i128::from(self.inserted_bytes)
            - i128::from(self.byte_end.0.saturating_sub(self.byte_start.0))
    }

    /// Returns the signed line delta applied to line numbers after the edit.
    #[must_use]
    pub fn line_delta(&self) -> i128 {
        i128::from(self.inserted_lines) - i128::from(self.removed_lines)
    }
}

/// Remaps one byte offset across an edit with the given affinity.
#[must_use]
pub fn remap_offset(offset: ByteOffset, edit: &AnchorEdit, affinity: AnchorAffinity) -> ByteOffset {
    if offset.0 <= edit.byte_start.0 {
        return offset;
    }
    if offset.0 >= edit.byte_end.0 {
        let delta = edit.byte_delta();
        let mapped = i128::from(offset.0).saturating_add(delta);
        return ByteOffset(mapped.clamp(0, i128::from(u64::MAX)) as u64);
    }
    // Offset falls strictly inside the replaced range.
    match affinity {
        AnchorAffinity::Start => edit.byte_start,
        AnchorAffinity::End => edit
            .byte_start
            .checked_add(edit.inserted_bytes)
            .unwrap_or(edit.byte_start),
    }
}

impl ViewAnchor {
    /// Creates an anchor at the document origin.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            caret: ByteOffset::ZERO,
            scroll_top_px: 0.0,
            horizontal_scroll_px: 0.0,
            viewport_line: 0,
        }
    }

    /// Remaps this view's caret, scroll, and viewport line across one document edit.
    ///
    /// `edit_start_line` and `edit_end_line` are the physical line range the edit
    /// touched, used to shift `viewport_line` when the edit lands before it.
    #[must_use]
    pub fn remap(
        &self,
        edit: &AnchorEdit,
        edit_start_line: u64,
        edit_end_line: u64,
        caret_affinity: AnchorAffinity,
    ) -> Self {
        let caret = remap_offset(self.caret, edit, caret_affinity);
        let viewport_line =
            remap_line_number(self.viewport_line, edit_start_line, edit_end_line, edit);
        Self {
            caret,
            scroll_top_px: self.scroll_top_px,
            horizontal_scroll_px: self.horizontal_scroll_px,
            viewport_line,
        }
    }
}

impl SelectionAnchor {
    /// Creates a collapsed selection anchor at `offset`.
    #[must_use]
    pub const fn caret(offset: ByteOffset) -> Self {
        Self {
            anchor: offset,
            head: offset,
            anchor_affinity: AnchorAffinity::Start,
            head_affinity: AnchorAffinity::End,
        }
    }

    /// Remaps both selection endpoints across one document edit.
    #[must_use]
    pub fn remap(&self, edit: &AnchorEdit) -> Self {
        Self {
            anchor: remap_offset(self.anchor, edit, self.anchor_affinity),
            head: remap_offset(self.head, edit, self.head_affinity),
            anchor_affinity: self.anchor_affinity,
            head_affinity: self.head_affinity,
        }
    }
}

/// Shifts a physical line number across an edit that touched `[edit_start_line, edit_end_line)`.
#[must_use]
pub fn remap_line_number(
    line: u64,
    edit_start_line: u64,
    edit_end_line: u64,
    edit: &AnchorEdit,
) -> u64 {
    if line < edit_start_line {
        return line;
    }
    if line >= edit_end_line {
        let delta = edit.line_delta();
        let mapped = i128::from(line).saturating_add(delta);
        return mapped.clamp(0, i128::from(u64::MAX)) as u64;
    }
    // Line falls inside the edited range; collapse to the edit start.
    edit_start_line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies offsets before, inside, and after an insert remap correctly.
    #[test]
    fn insert_before_inside_after_anchor() {
        let edit = AnchorEdit::insertion(ByteOffset(10), 5, 0);
        assert_eq!(
            remap_offset(ByteOffset(5), &edit, AnchorAffinity::Start),
            ByteOffset(5)
        );
        assert_eq!(
            remap_offset(ByteOffset(10), &edit, AnchorAffinity::Start),
            ByteOffset(10)
        );
        assert_eq!(
            remap_offset(ByteOffset(20), &edit, AnchorAffinity::Start),
            ByteOffset(25)
        );
    }

    /// Verifies delete and replace collapse interior offsets by affinity.
    #[test]
    fn delete_and_replace_collapse_interior_by_affinity() {
        let delete = AnchorEdit::deletion(ByteOffset(10), ByteOffset(20), 0);
        assert_eq!(
            remap_offset(ByteOffset(15), &delete, AnchorAffinity::Start),
            ByteOffset(10)
        );
        assert_eq!(
            remap_offset(ByteOffset(15), &delete, AnchorAffinity::End),
            ByteOffset(10)
        );
        assert_eq!(
            remap_offset(ByteOffset(25), &delete, AnchorAffinity::Start),
            ByteOffset(15)
        );

        let replace = AnchorEdit::replace(ByteOffset(10), ByteOffset(20), 4, 0, 0);
        assert_eq!(
            remap_offset(ByteOffset(15), &replace, AnchorAffinity::Start),
            ByteOffset(10)
        );
        assert_eq!(
            remap_offset(ByteOffset(15), &replace, AnchorAffinity::End),
            ByteOffset(14)
        );
        assert_eq!(
            remap_offset(ByteOffset(25), &replace, AnchorAffinity::Start),
            ByteOffset(19)
        );
    }

    /// Verifies independent views over one document remap without cross-talk.
    #[test]
    fn multiple_views_remap_independently() {
        let edit = AnchorEdit::insertion(ByteOffset(100), 50, 2);
        let view_a = ViewAnchor {
            caret: ByteOffset(50),
            scroll_top_px: 0.0,
            horizontal_scroll_px: 0.0,
            viewport_line: 3,
        };
        let view_b = ViewAnchor {
            caret: ByteOffset(200),
            scroll_top_px: 40.0,
            horizontal_scroll_px: 0.0,
            viewport_line: 10,
        };
        let mapped_a = view_a.remap(&edit, 5, 5, AnchorAffinity::Start);
        let mapped_b = view_b.remap(&edit, 5, 5, AnchorAffinity::Start);
        assert_eq!(mapped_a.caret, ByteOffset(50));
        assert_eq!(mapped_a.viewport_line, 3);
        assert_eq!(mapped_b.caret, ByteOffset(250));
        assert_eq!(mapped_b.viewport_line, 12);
        assert_eq!(mapped_b.scroll_top_px, 40.0);
    }

    /// Verifies selection anchors remap both endpoints with independent affinities.
    #[test]
    fn selection_anchor_remaps_both_endpoints() {
        let selection = SelectionAnchor {
            anchor: ByteOffset(15),
            head: ByteOffset(25),
            anchor_affinity: AnchorAffinity::Start,
            head_affinity: AnchorAffinity::End,
        };
        let edit = AnchorEdit::replace(ByteOffset(10), ByteOffset(20), 4, 0, 0);
        let mapped = selection.remap(&edit);
        assert_eq!(mapped.anchor, ByteOffset(10));
        assert_eq!(mapped.head, ByteOffset(19));
    }
}
