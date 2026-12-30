// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `RowX` click-to-caret geometry, two-stage `disjoint + pending` pointer
//! selection state machine, sticky vertical goal navigation, and context-menu anchoring.
//!
//! Design rationale:
//! - Reuses `kpui::types::text_span::compute_grapheme_boundaries` (UAX #29) and
//!   `editing_helpers::word_bounds_at` so click-to-caret, drag, double-click word,
//!   and triple-click line never split CJK, emoji ZWJ, or combining clusters.
//! - Keeps active drag state in `pending: Option<PendingSelection>` strictly separated
//!   from committed `disjoint: SelectionSet` so `Escape` / capture loss cancels cleanly.

mod row_x;
#[cfg(test)]
mod tests;

pub use row_x::{RowMetrics, RowXCluster, RowXLayout};

use kpui::types::text_span::compute_grapheme_boundaries;

use crate::editing_helpers::word_bounds_at;
use crate::multicursor::{CursorRange, SelectionSet};

/// Direction for horizontal grapheme-cluster navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HorizontalStep {
    /// Moves toward the start of the document.
    Backward,
    /// Moves toward the end of the document.
    Forward,
}

/// Direction for vertical line navigation preserving `preferred_x_px`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalStep {
    /// Moves one line toward the top of the document.
    Up,
    /// Moves one line toward the bottom of the document.
    Down,
}

/// Whether navigation collapses or extends the active selection anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMode {
    /// Collapses anchor to the new caret head.
    Move,
    /// Keeps the existing anchor and extends the selection head.
    Extend,
}

/// Click granularity governing double-click word and triple-click line selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickGranularity {
    /// Single click: grapheme-snapped caret.
    Grapheme,
    /// Double click: word-class boundary span (`word_bounds_at`).
    Word,
    /// Triple click: full logical line (including trailing line ending when present).
    Line,
}

impl ClickGranularity {
    /// Derives granularity from OS click count (`1` -> grapheme, `2` -> word, `3+` -> line).
    #[must_use]
    pub const fn from_click_count(click_count: u8) -> Self {
        match click_count {
            0 | 1 => Self::Grapheme,
            2 => Self::Word,
            _ => Self::Line,
        }
    }
}

/// Pointer modifiers active when initiating a press or drag gesture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerGestureModifiers {
    /// Extends the active selection while preserving its anchor.
    pub shift: bool,
    /// Toggles or adds a secondary cursor (`Alt+Click`).
    pub alt: bool,
}

/// Uncommitted drag selection kept separate from committed `disjoint` selections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingSelection {
    /// Anchor byte range captured on pointer down (fixed during drag).
    pub anchor_start: usize,
    /// Exclusive anchor byte end captured on pointer down.
    pub anchor_end: usize,
    /// Current head byte offset updated during pointer move.
    pub head: usize,
    /// Selection granularity locked for the lifetime of this drag.
    pub granularity: ClickGranularity,
    /// Whether this pending drag appends to `disjoint` (from `Alt+Click`) or replaces it.
    pub additive: bool,
}

impl PendingSelection {
    /// Computes the ordered `(anchor, head)` byte pair for this in-flight drag.
    #[must_use]
    pub fn ordered_range(&self, text: &str) -> (usize, usize) {
        let (head_s, head_e) = expand_to_granularity(text, self.head, self.granularity);
        if head_e >= self.anchor_end {
            (self.anchor_start, head_e)
        } else {
            (self.anchor_end, head_s)
        }
    }
}

/// Dual-mode context-menu anchor for keyboard and pointer invocations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContextMenuAnchor {
    /// Fixed to screen/window logical coordinates (e.g. menu key / toolbar).
    PinnedToScreen { x_px: f64, y_px: f64 },
    /// Anchored to a document position so it follows scrolling and hides off-viewport.
    PinnedToEditor {
        line: usize,
        byte_col: usize,
        offset_x_px: f64,
        offset_y_px: f64,
    },
}

impl ContextMenuAnchor {
    /// Reports whether this context menu remains visible when `[top_line, bottom_line)` is shown.
    #[must_use]
    pub const fn is_visible_in_viewport(&self, top_line: usize, bottom_line: usize) -> bool {
        match *self {
            Self::PinnedToScreen { .. } => true,
            Self::PinnedToEditor { line, .. } => line >= top_line && line < bottom_line,
        }
    }
}

/// Two-stage selection gesture session (`disjoint` committed + `pending` in-flight drag).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditorPointerSession {
    disjoint: SelectionSet,
    pending: Option<PendingSelection>,
    context_menu: Option<ContextMenuAnchor>,
}

impl EditorPointerSession {
    /// Creates a session with one collapsed caret at `offset`.
    #[must_use]
    pub fn new(offset: usize) -> Self {
        Self {
            disjoint: SelectionSet::single(offset),
            pending: None,
            context_menu: None,
        }
    }

    /// Returns the committed, non-overlapping `SelectionSet`.
    #[must_use]
    pub const fn disjoint(&self) -> &SelectionSet {
        &self.disjoint
    }

    /// Returns the in-flight drag selection, if a pointer drag is active.
    #[must_use]
    pub const fn pending(&self) -> Option<PendingSelection> {
        self.pending
    }

    /// Returns the active context-menu anchor, if open.
    #[must_use]
    pub const fn context_menu(&self) -> Option<ContextMenuAnchor> {
        self.context_menu
    }

    /// Begins a pointer press at `byte_offset` with click count and modifiers.
    pub fn pointer_down(
        &mut self,
        text: &str,
        byte_offset: usize,
        click_count: u8,
        mods: PointerGestureModifiers,
    ) {
        let clamped = clamp_char_boundary(text, byte_offset);
        let granularity = ClickGranularity::from_click_count(click_count);
        if mods.alt && granularity == ClickGranularity::Grapheme && !mods.shift {
            let _ = self.disjoint.toggle_cursor_at(clamped);
            self.pending = None;
            return;
        }
        if mods.shift && granularity == ClickGranularity::Grapheme {
            let primary = self.disjoint.primary();
            self.pending = Some(PendingSelection {
                anchor_start: primary.anchor,
                anchor_end: primary.anchor,
                head: clamped,
                granularity: ClickGranularity::Grapheme,
                additive: false,
            });
            return;
        }
        let (anchor_start, anchor_end) = expand_to_granularity(text, clamped, granularity);
        self.pending = Some(PendingSelection {
            anchor_start,
            anchor_end,
            head: clamped,
            granularity,
            additive: mods.alt,
        });
    }

    /// Updates the in-flight drag head; no-op when no drag is active.
    pub fn pointer_move(&mut self, text: &str, byte_offset: usize) -> bool {
        let Some(pending) = self.pending.as_mut() else {
            return false;
        };
        let clamped = clamp_char_boundary(text, byte_offset);
        if pending.head == clamped {
            return false;
        }
        pending.head = clamped;
        true
    }

    /// Commits the in-flight drag into `disjoint` and clears `pending`.
    pub fn pointer_up(&mut self, text: &str) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        let (anchor, head) = pending.ordered_range(text);
        if pending.additive {
            let _ = self.disjoint.add_range(anchor, head);
        } else {
            self.disjoint = SelectionSet::from_ranges(vec![(anchor, head)], 0);
        }
        true
    }

    /// Cancels an active drag (e.g. `Escape` or `WM_CAPTURECHANGED`), preserving prior `disjoint`.
    pub fn cancel_pending(&mut self) -> bool {
        self.pending.take().is_some()
    }

    /// Returns the effective selections to render (overlaying `pending` without mutating `disjoint`).
    #[must_use]
    pub fn render_selections(&self, text: &str) -> Vec<CursorRange> {
        let Some(pending) = self.pending else {
            return self.disjoint.selections().to_vec();
        };
        let (anchor, head) = pending.ordered_range(text);
        if !pending.additive {
            return vec![CursorRange::new(self.disjoint.primary().id, anchor, head)];
        }
        let mut preview = self.disjoint.clone();
        let _ = preview.add_range(anchor, head);
        preview.selections().to_vec()
    }

    /// Opens a context menu anchored to the supplied screen or editor location.
    pub fn open_context_menu(&mut self, anchor: ContextMenuAnchor) {
        self.context_menu = Some(anchor);
    }

    /// Closes the active context menu, returning `true` when focus should return to the editor.
    pub fn close_context_menu(&mut self) -> bool {
        self.context_menu.take().is_some()
    }

    /// Moves or extends the primary selection horizontally by one grapheme cluster.
    pub fn move_horizontal(&mut self, text: &str, step: HorizontalStep, mode: SelectionMode) {
        self.pending = None;
        let primary = self.disjoint.primary();
        let target = step_grapheme(text, primary.head, step == HorizontalStep::Forward);
        let anchor = match mode {
            SelectionMode::Extend => primary.anchor,
            SelectionMode::Move => target,
        };
        self.disjoint = SelectionSet::from_ranges(vec![(anchor, target)], 0);
    }

    /// Moves or extends the primary selection vertically while preserving `preferred_x_px`.
    pub fn move_vertical_with_goal(
        &mut self,
        text: &str,
        metrics: RowMetrics,
        step: VerticalStep,
        mode: SelectionMode,
    ) {
        self.pending = None;
        let primary = self.disjoint.primary();
        let lines = line_byte_ranges(text);
        if lines.is_empty() {
            return;
        }
        let line_idx = lines
            .iter()
            .position(|&(s, e)| primary.head >= s && primary.head <= e)
            .unwrap_or(lines.len() - 1);
        let (cur_s, cur_e) = lines[line_idx];
        let cur_layout = RowXLayout::build(&text[cur_s..cur_e], metrics);
        let (_, cur_x) = cur_layout.position_at_byte(primary.head - cur_s);
        let goal_x = primary.preferred_x_px.map_or(cur_x, f64::from);

        let target_idx = match step {
            VerticalStep::Down => (line_idx + 1).min(lines.len() - 1),
            VerticalStep::Up => line_idx.saturating_sub(1),
        };
        let (dst_s, dst_e) = lines[target_idx];
        let dst_layout = RowXLayout::build(&text[dst_s..dst_e], metrics);
        let dst_local = dst_layout.byte_at_x(0, goal_x);
        let target = dst_s + dst_local;
        let anchor = match mode {
            SelectionMode::Extend => primary.anchor,
            SelectionMode::Move => target,
        };
        let mut next = SelectionSet::from_ranges(vec![(anchor, target)], 0);
        let _ = next.restore_preferred_x(goal_x as f32);
        self.disjoint = next;
    }

    /// Replaces `disjoint` directly (used after multi-cursor edits or undo restoration).
    pub fn set_disjoint(&mut self, selections: SelectionSet) {
        self.disjoint = selections;
        self.pending = None;
    }
}

impl SelectionSet {
    /// Stores the sticky vertical pixel column on the primary cursor without altering offsets.
    pub(crate) fn restore_preferred_x(&mut self, x_px: f32) -> bool {
        let idx = self.primary_idx;
        if let Some(cursor) = self.selections.get_mut(idx) {
            cursor.preferred_x_px = Some(x_px);
            return true;
        }
        false
    }
}

fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut pos = offset.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn line_byte_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = 0_usize;
    for part in text.split('\n') {
        let content = part.strip_suffix('\r').unwrap_or(part);
        ranges.push((start, start + content.len()));
        start += part.len() + 1;
    }
    ranges
}

fn expand_to_granularity(text: &str, offset: usize, granularity: ClickGranularity) -> (usize, usize) {
    let clamped = clamp_char_boundary(text, offset);
    match granularity {
        ClickGranularity::Grapheme => (clamped, clamped),
        ClickGranularity::Word => {
            let line_start = text[..clamped].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[clamped..]
                .find('\n')
                .map_or(text.len(), |i| clamped + i);
            let line = text[line_start..line_end]
                .strip_suffix('\r')
                .unwrap_or(&text[line_start..line_end]);
            let (ws, we) = word_bounds_at(line, clamped - line_start);
            (line_start + ws, line_start + we)
        }
        ClickGranularity::Line => {
            let line_start = text[..clamped].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[clamped..]
                .find('\n')
                .map_or(text.len(), |i| clamped + i + 1);
            (line_start, line_end)
        }
    }
}

fn step_grapheme(text: &str, offset: usize, forward: bool) -> usize {
    let clamped = clamp_char_boundary(text, offset);
    let boundaries = compute_grapheme_boundaries(text);
    if forward {
        boundaries
            .into_iter()
            .find(|&b| b > clamped)
            .unwrap_or(text.len())
    } else {
        boundaries
            .into_iter()
            .rev()
            .find(|&b| b < clamped)
            .unwrap_or(0)
    }
}
