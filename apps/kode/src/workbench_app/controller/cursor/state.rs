// @author kongweiguang
#![deny(unsafe_code)]

//! Authoritative per-view cursor state and edge-navigation enums.

/// Line boundary targeted by Home/End navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineEdge {
    Start,
    End,
}

/// Selection policy applied during caret edge navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SelectionMode {
    Clear,
    Extend,
}

/// Authoritative cursor and scroll offsets retained independently per `ViewId`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ViewCursorState {
    pub(crate) offset: u64,
    pub(crate) selection_anchor: Option<u64>,
    pub(crate) scroll_line: u64,
    /// Sub-line pixel offset in `[0, row_height)`; owned with `scroll_line` as one scroll value.
    pub(crate) scroll_sub_line_px: f64,
    pub(crate) scroll_col: usize,
    pub(crate) preferred_col: Option<usize>,
}

impl ViewCursorState {
    /// Returns the ordered `(start, end)` selection byte range when non-empty.
    pub(crate) fn selection_range(&self) -> Option<(u64, u64)> {
        let anchor = self.selection_anchor?;
        if anchor == self.offset {
            return None;
        }
        Some((anchor.min(self.offset), anchor.max(self.offset)))
    }

    /// Anchors selection at the current caret when no selection is already active.
    pub(crate) fn set_selection_from_current(&mut self) {
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.offset);
        }
    }

    /// Clears any active selection anchor without moving the caret.
    pub(crate) fn clear_selection(&mut self) {
        self.selection_anchor = None;
    }
}
