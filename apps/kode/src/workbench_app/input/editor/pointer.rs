// @author kongweiguang
#![deny(unsafe_code)]

//! Editor pointer selection state machine, hit-testing, edge auto-scroll, and IME rect lookup.

use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};

use super::super::filter::editor_owns_input;
use crate::workbench_app::messages::WorkbenchState;

/// OS-standard double/triple-click timing threshold in milliseconds.
pub(crate) const DOUBLE_CLICK_MS: u64 = 500;
/// OS-standard maximum pointer drift (Euclidean logical px) for multi-click chains.
pub(crate) const DOUBLE_CLICK_MAX_DRIFT_PX: f32 = 4.0;
/// Vertical margin in logical pixels triggering drag edge auto-scrolling.
pub(crate) const EDGE_SCROLL_MARGIN_PX: f32 = 24.0;
/// Minimum elapsed milliseconds between consecutive drag edge auto-scroll steps.
pub(crate) const EDGE_SCROLL_INTERVAL_MS: u64 = 45;
/// Base semantic node key for the center editor surface matching `emit/editor.rs`.
const EDITOR_SURFACE_KEY: NodeKey = NodeKey::from_str("kode/editor/surface");
/// Container key holding emitted visible editor rows (`node.child(10)`).
const EDITOR_LINES_KEY: NodeKey = EDITOR_SURFACE_KEY.child(10);
/// Default horizontal scroll columns per wheel notch when holding `Shift`.
const HORIZONTAL_WHEEL_COLS_PER_STEP: f32 = 4.0;
/// Base child index offset used by `emit/editor.rs` for each 1-based physical row.
const ROW_KEY_BASE: u64 = 100;

/// Multi-click classification emitted by `PointerSelectionState::register_click`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorClickKind {
    Single,
    Double,
    Triple,
}

/// Active drag selection granularity preserved for the lifetime of one mouse drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DragMode {
    #[default]
    Caret = 0,
    Word = 1,
    Line = 2,
}

impl DragMode {
    /// Returns the compact discriminant expected by `KodeWorkbench::extend_drag_selection_by_mode`.
    const fn code(self) -> u8 {
        self as u8
    }
}

/// Self-contained mouse click, drag, edge auto-scroll, and IME safety state machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PointerSelectionState {
    click_count: u8,
    last_click_ms: Option<u64>,
    last_click_pos: Option<Point<Px>>,
    dragging: bool,
    drag_mode: DragMode,
    drag_anchor_range: Option<(u64, u64)>,
    last_edge_scroll_ms: Option<u64>,
    ime_composing: bool,
}

impl PointerSelectionState {
    /// Creates an idle pointer selection state machine.
    pub(crate) const fn new() -> Self {
        Self {
            click_count: 0,
            last_click_ms: None,
            last_click_pos: None,
            dragging: false,
            drag_mode: DragMode::Caret,
            drag_anchor_range: None,
            last_edge_scroll_ms: None,
            ime_composing: false,
        }
    }

    /// Returns whether a drag selection gesture is currently active.
    #[cfg(test)]
    pub(crate) const fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Returns the active drag granularity and initial anchor range while dragging.
    pub(crate) const fn active_drag(&self) -> Option<(DragMode, (u64, u64))> {
        if let (true, Some(anchor)) = (self.dragging, self.drag_anchor_range) {
            Some((self.drag_mode, anchor))
        } else {
            None
        }
    }

    /// Returns whether an IME preedit composition session is currently active.
    pub(crate) const fn is_ime_composing(&self) -> bool {
        self.ime_composing
    }

    /// Records IME preedit state changes; beginning composition breaks any click streak.
    pub(crate) fn set_ime_composing(&mut self, composing: bool) {
        self.ime_composing = composing;
        if composing {
            self.reset_click_streak();
        }
    }

    /// Clears the click streak (must be called on any intervening key press, blur, or Escape).
    pub(crate) fn reset_click_streak(&mut self) {
        self.click_count = 0;
        self.last_click_ms = None;
        self.last_click_pos = None;
    }

    /// Classifies a pointer-down event as Single, Double, or Triple click (`<= 500ms`, `<= 4px`).
    pub(crate) fn register_click(&mut self, now_ms: u64, pos: Point<Px>) -> EditorClickKind {
        let within_chain = match (self.last_click_ms, self.last_click_pos) {
            (Some(prev_ms), Some(prev_pos)) => {
                let elapsed = now_ms.saturating_sub(prev_ms);
                let dx = pos.x.0 - prev_pos.x.0;
                let dy = pos.y.0 - prev_pos.y.0;
                elapsed <= DOUBLE_CLICK_MS
                    && dx.is_finite()
                    && dy.is_finite()
                    && (dx * dx + dy * dy) <= DOUBLE_CLICK_MAX_DRIFT_PX * DOUBLE_CLICK_MAX_DRIFT_PX
            }
            _ => false,
        };
        self.click_count = if within_chain {
            match self.click_count {
                1 => 2,
                2 => 3,
                _ => 1,
            }
        } else {
            1
        };
        self.last_click_ms = Some(now_ms);
        self.last_click_pos = Some(pos);
        match self.click_count {
            2 => EditorClickKind::Double,
            3 => EditorClickKind::Triple,
            _ => EditorClickKind::Single,
        }
    }

    /// Begins a pointer drag capture session for `mode` anchored at `anchor_range`.
    pub(crate) fn begin_drag(
        &mut self,
        mode: DragMode,
        anchor_range: (u64, u64),
    ) -> CaptureRequest {
        self.dragging = true;
        self.drag_mode = mode;
        self.drag_anchor_range = Some(anchor_range);
        self.last_edge_scroll_ms = None;
        CaptureRequest::Start
    }

    /// Ends an active drag capture session and releases pointer capture.
    pub(crate) fn end_drag(&mut self) -> CaptureRequest {
        let was_dragging = self.dragging;
        self.dragging = false;
        self.drag_anchor_range = None;
        self.last_edge_scroll_ms = None;
        if was_dragging {
            CaptureRequest::Release
        } else {
            CaptureRequest::Keep
        }
    }

    /// Converges cleanly on Escape, capture loss, focus loss, or click during IME composition.
    pub(crate) fn cancel_on_ime_or_blur(&mut self) -> CaptureRequest {
        self.ime_composing = false;
        self.reset_click_streak();
        self.end_drag()
    }

    /// Computes elapsed-time drag edge auto-scroll line delta (`-1`, `0`, or `+1`).
    pub(crate) fn edge_scroll_step(
        &mut self,
        now_ms: u64,
        pointer_y: f32,
        viewport_top: f32,
        viewport_bottom: f32,
    ) -> i64 {
        if !self.dragging || !pointer_y.is_finite() || viewport_bottom <= viewport_top {
            return 0;
        }
        let dir = if pointer_y < viewport_top + EDGE_SCROLL_MARGIN_PX {
            -1_i64
        } else if pointer_y > viewport_bottom - EDGE_SCROLL_MARGIN_PX {
            1_i64
        } else {
            self.last_edge_scroll_ms = None;
            return 0;
        };
        let elapsed_ok = match self.last_edge_scroll_ms {
            None => true,
            Some(prev) => now_ms.saturating_sub(prev) >= EDGE_SCROLL_INTERVAL_MS,
        };
        if !elapsed_ok {
            return 0;
        }
        self.last_edge_scroll_ms = Some(now_ms);
        dir
    }
}

/// Resolved target beneath a logical `Px` pointer event inside the editor surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorPointerTarget {
    /// Click inside a line's code region with optional exact byte offset from `text_hit_test`.
    CodeLine {
        line_number: u64,
        byte_in_line: Option<usize>,
    },
    /// Click inside the line-number gutter for a 1-based physical line.
    Gutter { line_number: u64 },
    /// Outside any active editor row.
    Outside,
}

/// Resolves a window-logical `Px` pointer position into gutter vs code hit target.
///
/// Individual editor rows, gutters, and text runs do not register click bindings, so
/// `ctx.hit_test(pt)` reports `EDITOR_SURFACE_KEY`. We verify the surface is topmost
/// (unoccluded by modals/popups) and then resolve the exact row and text span via
/// `ctx.node_bounds` and `ctx.text_hit_test`.
pub(crate) fn resolve_pointer_target(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    visible_line_numbers: &[u64],
    active_line_caret: Option<(u64, usize)>,
) -> EditorPointerTarget {
    let Some(hit) = ctx.hit_test(pt) else {
        return EditorPointerTarget::Outside;
    };
    let surface_key = LocalNodeKey::semantic(EDITOR_SURFACE_KEY);
    let inside_surface = hit.local_key() == surface_key
        || ctx
            .ancestors(hit)
            .any(|ancestor| ancestor.local_key() == surface_key);
    if !inside_surface {
        return EditorPointerTarget::Outside;
    }
    for &line_number in visible_line_numbers {
        let row_key = EDITOR_LINES_KEY.child(ROW_KEY_BASE.saturating_add(line_number));
        let row_bounds = ctx
            .node_bounds(LocalNodeKey::semantic(row_key))
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(0))));
        let Some(bounds) = row_bounds else {
            continue;
        };
        if pt.y.0 < bounds.origin.y.0 || pt.y.0 >= bounds.origin.y.0 + bounds.size.height.0 {
            continue;
        }
        if let Some(gutter_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(1)))
            && pt.x.0 < gutter_bounds.origin.x.0 + gutter_bounds.size.width.0
        {
            return EditorPointerTarget::Gutter { line_number };
        }
        let prefix_key = LocalNodeKey::semantic(row_key.child(4));
        let suffix_key = LocalNodeKey::semantic(row_key.child(6));
        let prefix_bounds = ctx.node_bounds(prefix_key);
        let suffix_bounds = ctx.node_bounds(suffix_key);
        if let (Some((act_line, caret_byte)), Some(suf_bounds)) = (active_line_caret, suffix_bounds)
            && act_line == line_number
            && pt.x.0 >= suf_bounds.origin.x.0
        {
            let byte_in_line = if pt.x.0 >= suf_bounds.origin.x.0 + suf_bounds.size.width.0 {
                Some(usize::MAX)
            } else {
                ctx.text_hit_test(suffix_key, pt)
                    .map(|c| caret_byte.saturating_add(c.byte_offset()))
            };
            return EditorPointerTarget::CodeLine {
                line_number,
                byte_in_line,
            };
        }
        if let Some(pre_bounds) = prefix_bounds {
            let byte_in_line = if suffix_bounds.is_none()
                && pt.x.0 >= pre_bounds.origin.x.0 + pre_bounds.size.width.0
            {
                Some(usize::MAX)
            } else {
                ctx.text_hit_test(prefix_key, pt).map(|c| c.byte_offset())
            };
            return EditorPointerTarget::CodeLine {
                line_number,
                byte_in_line,
            };
        }
        return EditorPointerTarget::CodeLine {
            line_number,
            byte_in_line: Some(0),
        };
    }
    EditorPointerTarget::Outside
}

/// Handles mouse button down: single, double, triple, gutter, Shift+Click, and IME cancel.
pub(crate) fn handle_pointer_down(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    shift: bool,
    target: EditorPointerTarget,
) -> CaptureRequest {
    if !editor_owns_input(state) {
        return pointer.cancel_on_ime_or_blur();
    }
    if pointer.is_ime_composing() {
        pointer.set_ime_composing(false);
    }
    let Some(byte_offset) = resolve_doc_byte(state, target) else {
        return CaptureRequest::Keep;
    };
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return CaptureRequest::Keep;
    };
    if matches!(target, EditorPointerTarget::Gutter { .. }) {
        pointer.reset_click_streak();
        let line_range = controller
            .select_line_at_byte(byte_offset)
            .unwrap_or((byte_offset, byte_offset));
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        state.shell.w6.editor_dragging = true;
        return pointer.begin_drag(DragMode::Line, line_range);
    }
    if shift {
        pointer.reset_click_streak();
        controller.place_cursor_at_byte(byte_offset, true);
        let anchor = controller
            .active_view_state()
            .selection_anchor
            .unwrap_or(byte_offset);
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        state.shell.w6.editor_dragging = true;
        return pointer.begin_drag(DragMode::Caret, (anchor, anchor));
    }
    let kind = pointer.register_click(now_ms, pt);
    let (mode, anchor_range) = match kind {
        EditorClickKind::Single => {
            controller.place_cursor_at_byte(byte_offset, false);
            (DragMode::Caret, (byte_offset, byte_offset))
        }
        EditorClickKind::Double => {
            let range = controller
                .select_word_at_byte(byte_offset)
                .unwrap_or((byte_offset, byte_offset));
            (DragMode::Word, range)
        }
        EditorClickKind::Triple => {
            let range = controller
                .select_line_at_byte(byte_offset)
                .unwrap_or((byte_offset, byte_offset));
            (DragMode::Line, range)
        }
    };
    state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    state.shell.w6.editor_dragging = true;
    pointer.begin_drag(mode, anchor_range)
}

/// Extends active drag selection and applies elapsed-time edge auto-scroll when near top/bottom.
pub(crate) fn handle_pointer_move(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    target: EditorPointerTarget,
    viewport_bounds: Option<Rect<Px>>,
) -> CaptureRequest {
    let Some((mode, anchor_range)) = pointer.active_drag() else {
        return CaptureRequest::Keep;
    };
    if let Some(bounds) = viewport_bounds {
        let scroll_delta = pointer.edge_scroll_step(
            now_ms,
            pt.y.0,
            bounds.origin.y.0,
            bounds.origin.y.0 + bounds.size.height.0,
        );
        if scroll_delta != 0
            && let Ok(mut controller) = state.controller.try_borrow_mut()
        {
            controller.scroll_active_vertical(scroll_delta);
            state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        }
    }
    if let Some(byte_offset) = resolve_doc_byte(state, target)
        && let Ok(mut controller) = state.controller.try_borrow_mut()
    {
        controller.extend_drag_selection_by_mode(byte_offset, mode.code(), anchor_range);
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
    }
    CaptureRequest::Keep
}

/// Completes a drag selection gesture and releases pointer capture.
pub(crate) fn handle_pointer_up(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> CaptureRequest {
    state.shell.w6.editor_dragging = false;
    pointer.end_drag()
}

/// Converges drag, click streak, and IME state safely on Escape, blur, or capture loss.
pub(crate) fn handle_pointer_cancel_or_blur(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> CaptureRequest {
    state.shell.w6.editor_dragging = false;
    pointer.cancel_on_ime_or_blur()
}

/// Tracks active IME composition state and resets click chains when composition starts.
pub(crate) fn handle_ime_composition_change(pointer: &mut PointerSelectionState, composing: bool) {
    pointer.set_ime_composing(composing);
}

/// Handles `Shift+Wheel` horizontal scrolling inside the active editor view.
pub(crate) fn handle_horizontal_wheel(state: &mut WorkbenchState, delta_y: f32) -> bool {
    if !delta_y.is_finite() || delta_y == 0.0 || !editor_owns_input(state) {
        return false;
    }
    let steps = (delta_y / 120.0).clamp(-8.0, 8.0);
    let cols = (steps * HORIZONTAL_WHEEL_COLS_PER_STEP).round() as i64;
    let delta_cols = if cols == 0 {
        if delta_y > 0.0 { -1 } else { 1 }
    } else {
        -cols
    };
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    controller.scroll_active_horizontal(delta_cols)
}

/// Computes the window-logical caret rectangle for `PlatformCommand::SetImeCursorArea`.
pub(crate) fn compute_ime_cursor_area(
    ctx: &EventCtx<'_>,
    line_number: u64,
    cursor_in_slice: usize,
) -> Option<Rect<Px>> {
    let row_key = EDITOR_LINES_KEY.child(ROW_KEY_BASE.saturating_add(line_number));
    let prefix_key = LocalNodeKey::semantic(row_key.child(4));
    ctx.text_caret_rect(prefix_key, cursor_in_slice)
        .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(5))))
        .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(3))))
}

/// Converts a resolved `EditorPointerTarget` into an authoritative document byte offset.
fn resolve_doc_byte(state: &WorkbenchState, target: EditorPointerTarget) -> Option<u64> {
    let controller = state.controller.try_borrow().ok()?;
    match target {
        EditorPointerTarget::Outside => None,
        EditorPointerTarget::Gutter { line_number } => controller
            .line_byte_range_for_view(line_number)
            .map(|(start, _)| start),
        EditorPointerTarget::CodeLine {
            line_number,
            byte_in_line,
        } => {
            let (start, end) = controller.line_byte_range_for_view(line_number)?;
            match byte_in_line {
                Some(rel) => Some(start.saturating_add(rel as u64).min(end)),
                None => Some(start),
            }
        }
    }
}

#[cfg(test)]
mod tests;
