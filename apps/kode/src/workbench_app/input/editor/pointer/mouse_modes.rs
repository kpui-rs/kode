// @author kongweiguang
#![deny(unsafe_code)]

//! Phase 7 editor mouse modes (`WP-P7-MOUSE`):
//! - `Alt+Drag` rectangular column / box selection (`ColumnSelectionState`)
//! - Drag-and-drop selected text move / `Ctrl` copy (`MoveTextDragState`)
//! - Winc distance-scaled viewport-edge auto-scroll ramp (`(6.0 + 6.0 * lines).min(120.0)`)

use kode_buffer::ByteOffset;
use kpui::prelude::{Point, Px};

use crate::workbench_app::messages::WorkbenchState;

/// Minimum pointer displacement before `Alt+Drag` or `MoveText` transitions into active drag.
/// Matches the Windows OS drag threshold (`SM_CXDRAG`/`SM_CYDRAG` default `4px`).
pub(crate) use crate::workbench_app::chrome::tokens::DOUBLE_CLICK_MAX_DRIFT_PX as DRAG_SLOP_PX;
/// Maximum elapsed step clamped for edge auto-scroll ticks (`100ms`, matching Winc).
pub(crate) const MAX_EDGE_SCROLL_ELAPSED_MS: u64 = 100;

/// Rectangular column / box selection state (`Alt+Drag`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColumnSelectionState {
    pub(crate) press_pt: Point<Px>,
    pub(crate) anchor_line: u64,
    pub(crate) anchor_col: usize,
    pub(crate) head_line: u64,
    pub(crate) head_col: usize,
    pub(crate) active: bool,
}

impl ColumnSelectionState {
    /// Creates a pending column selection anchored at `(line_1based, col)` until `DRAG_SLOP_PX`.
    #[must_use]
    pub(crate) const fn begin(press_pt: Point<Px>, line_1based: u64, col: usize) -> Self {
        Self {
            press_pt,
            anchor_line: line_1based,
            anchor_col: col,
            head_line: line_1based,
            head_col: col,
            active: false,
        }
    }

    /// Updates the rectangular selection head, activating once displacement exceeds `DRAG_SLOP_PX`.
    pub(crate) fn update(&mut self, pt: Point<Px>, line_1based: u64, col: usize) -> bool {
        let dx = (pt.x.0 - self.press_pt.x.0).abs();
        let dy = (pt.y.0 - self.press_pt.y.0).abs();
        if !self.active && dx < DRAG_SLOP_PX && dy < DRAG_SLOP_PX {
            return false;
        }
        self.active = true;
        let changed = self.head_line != line_1based || self.head_col != col;
        self.head_line = line_1based;
        self.head_col = col;
        changed
    }

    /// Computes ordered inclusive 1-based `(first_line, last_line)` and `(left_col, right_col)`.
    #[must_use]
    pub(crate) const fn rect(&self) -> ((u64, u64), (usize, usize)) {
        let (l0, l1) = if self.anchor_line <= self.head_line {
            (self.anchor_line, self.head_line)
        } else {
            (self.head_line, self.anchor_line)
        };
        let (c0, c1) = if self.anchor_col <= self.head_col {
            (self.anchor_col, self.head_col)
        } else {
            (self.head_col, self.anchor_col)
        };
        ((l0, l1), (c0, c1))
    }
}

/// Drag-and-drop selected text move / `Ctrl`-copy state (mirrors Winc `Drag::MoveText`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MoveTextDragState {
    pub(crate) press_pt: Point<Px>,
    pub(crate) press_byte: u64,
    pub(crate) sel_start: u64,
    pub(crate) sel_end: u64,
    pub(crate) drop_byte: u64,
    pub(crate) moving: bool,
}

impl MoveTextDragState {
    /// Arms a text move drag when pressing inside an existing primary selection.
    #[must_use]
    pub(crate) const fn begin(
        press_pt: Point<Px>,
        press_byte: u64,
        sel_start: u64,
        sel_end: u64,
    ) -> Self {
        Self {
            press_pt,
            press_byte,
            sel_start,
            sel_end,
            drop_byte: press_byte,
            moving: false,
        }
    }

    /// Updates drop target; activates moving mode once pointer travels past `DRAG_SLOP_PX`.
    pub(crate) fn update(&mut self, pt: Point<Px>, target_byte: u64) -> bool {
        let dx = (pt.x.0 - self.press_pt.x.0).abs();
        let dy = (pt.y.0 - self.press_pt.y.0).abs();
        if !self.moving && dx < DRAG_SLOP_PX && dy < DRAG_SLOP_PX {
            return false;
        }
        self.moving = true;
        self.drop_byte = target_byte;
        true
    }
}

/// Computes Winc's smooth distance-scaled edge auto-scroll speed (lines/second).
///
/// Tight near edge = `6 lines/s`, accelerating by `+6 lines/s` per row past edge, capped at `120`.
#[must_use]
pub(crate) fn drag_scroll_speed_lps(lines_past_edge: f32) -> f32 {
    if !lines_past_edge.is_finite() || lines_past_edge <= 0.0 {
        return 0.0;
    }
    (6.0 + 6.0 * lines_past_edge).min(120.0)
}

/// Computes fractional signed auto-scroll line delta for an elapsed tick past viewport edges.
///
/// Speed scales continuously with overshoot distance past the actual viewport edge (no dead
/// margin inside the viewport and no per-frame quantization).
#[cfg(test)]
#[must_use]
pub(crate) fn compute_edge_scroll_lines(
    pointer_y: f32,
    viewport_top: f32,
    viewport_bottom: f32,
    _margin_px: f32,
    row_height_px: f32,
    elapsed_ms: u64,
) -> f64 {
    if !pointer_y.is_finite() || viewport_bottom <= viewport_top || row_height_px <= 0.0 {
        return 0.0;
    }
    let dt_secs = (elapsed_ms.min(MAX_EDGE_SCROLL_ELAPSED_MS) as f64) / 1000.0;
    if dt_secs <= 0.0 {
        return 0.0;
    }
    let (dir, past_px) = if pointer_y < viewport_top {
        (-1.0_f64, f64::from(viewport_top - pointer_y))
    } else if pointer_y > viewport_bottom {
        (1.0_f64, f64::from(pointer_y - viewport_bottom))
    } else {
        return 0.0;
    };
    let lines_past = (past_px / f64::from(row_height_px)) as f32;
    let speed = f64::from(drag_scroll_speed_lps(lines_past));
    dir * speed * dt_secs
}

/// Projects `column` selection onto per-line byte offsets and updates carets + primary selection.
pub(crate) fn apply_column_selection_to_state(
    state: &mut WorkbenchState,
    col_sel: ColumnSelectionState,
) {
    let ((first_line, last_line), (left_col, right_col)) = col_sel.rect();
    let mut carets = Vec::new();
    let mut extra_selections = Vec::new();
    let mut primary_range = None;
    {
        let Ok(controller) = state.controller.try_borrow() else {
            return;
        };
        for line_no in first_line..=last_line {
            let Some((line_start, line_end)) = controller.line_byte_range_for_view(line_no) else {
                continue;
            };
            let Some(text) = controller.line_text_for_view(line_no) else {
                continue;
            };
            let b_left = grapheme_col_to_byte(&text, left_col);
            let b_right = grapheme_col_to_byte(&text, right_col);
            let abs_left = line_start.saturating_add(b_left as u64).min(line_end);
            let abs_right = line_start.saturating_add(b_right as u64).min(line_end);
            let head = if col_sel.head_col >= col_sel.anchor_col {
                abs_right
            } else {
                abs_left
            };
            let anchor = if col_sel.head_col >= col_sel.anchor_col {
                abs_left
            } else {
                abs_right
            };
            if line_no == col_sel.head_line {
                primary_range = Some((anchor, head));
            } else {
                carets.push(head);
                if abs_left < abs_right {
                    extra_selections.push((abs_left, abs_right));
                }
            }
        }
    }
    if let (Some((anchor, head)), Ok(mut controller)) =
        (primary_range, state.controller.try_borrow_mut())
    {
        controller.select_byte_range(anchor, head);
    }
    carets.sort_unstable();
    carets.dedup();
    state.shell.w6.editor_extra_carets = carets;
    state.shell.w6.editor_extra_selections = extra_selections;
    state.shell.w6.multi_cursor_count = 1 + state.shell.w6.editor_extra_carets.len();
}

/// Executes an atomic `MoveTextDrag` release: collapses caret when not moved, or moves/copies
/// selected text to `drop_byte` in one Undo step.
pub(crate) fn commit_move_text_drag(
    state: &mut WorkbenchState,
    drag: MoveTextDragState,
    copy: bool,
) {
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return;
    };
    if !drag.moving {
        controller.place_cursor_at_byte(drag.press_byte, false);
        return;
    }
    let drop = drag.drop_byte;
    if !copy && drop >= drag.sel_start && drop <= drag.sel_end {
        // Dropping onto the original selection leaves content untouched.
        return;
    }
    let Ok(doc_text) = controller.active_buffer_text() else {
        return;
    };
    let (s, e) = (drag.sel_start as usize, drag.sel_end as usize);
    let Some(payload) = doc_text.get(s..e).map(str::to_owned) else {
        return;
    };
    if copy {
        let end_off = drop.saturating_add(payload.len() as u64);
        if controller
            .edit_active_with_caret(ByteOffset(drop), ByteOffset(drop), &payload, end_off)
            .is_ok()
        {
            controller.select_byte_range(drop, end_off);
        }
        return;
    }
    // Single atomic edit spanning both the removed source and the destination insertion point.
    let (span_start, span_end, rebuilt, new_sel_start) = if drop < drag.sel_start {
        let d = drop as usize;
        let between = doc_text.get(d..s).unwrap_or("");
        let mut out = String::with_capacity(payload.len() + between.len());
        out.push_str(&payload);
        out.push_str(between);
        (drop, drag.sel_end, out, drop)
    } else {
        let d = drop as usize;
        let between = doc_text.get(e..d).unwrap_or("");
        let mut out = String::with_capacity(between.len() + payload.len());
        out.push_str(between);
        out.push_str(&payload);
        let new_start = drag.sel_start.saturating_add(between.len() as u64);
        (drag.sel_start, drop, out, new_start)
    };
    let new_sel_end = new_sel_start.saturating_add(payload.len() as u64);
    if controller
        .edit_active_with_caret(
            ByteOffset(span_start),
            ByteOffset(span_end),
            &rebuilt,
            new_sel_end,
        )
        .is_ok()
    {
        controller.select_byte_range(new_sel_start, new_sel_end);
    }
}

/// Converts a 0-based grapheme column within `text` into a UTF-8 byte offset.
#[must_use]
pub(crate) fn grapheme_col_to_byte(text: &str, col: usize) -> usize {
    let bounds = kpui::types::text_span::compute_grapheme_boundaries(text);
    let idx = col.min(bounds.len().saturating_sub(1));
    bounds.get(idx).copied().unwrap_or(text.len())
}

/// Converts a UTF-8 byte offset within `text` into a 0-based grapheme column.
#[must_use]
pub(crate) fn byte_to_grapheme_col(text: &str, byte_offset: usize) -> usize {
    let bounds = kpui::types::text_span::compute_grapheme_boundaries(text);
    let clamped = byte_offset.min(text.len());
    bounds.partition_point(|&b| b <= clamped).saturating_sub(1)
}
