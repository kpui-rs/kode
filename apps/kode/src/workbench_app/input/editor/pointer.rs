// @author kongweiguang
#![deny(unsafe_code)]

//! Editor pointer selection state machine (`disjoint + pending`), `RowXLayout` hit-testing,
//! `Alt+Click` multi-cursor toggling, edge auto-scroll, `f64` scrollbar drag, and IME lookup.

use kode_editor::selection_gesture::{
    ClickGranularity, EditorPointerSession, PointerGestureModifiers,
};
use kpui::prelude::{CaptureRequest, NodeKey, Point, Px, Rect};

use super::super::filter::editor_owns_input;
use crate::workbench_app::messages::WorkbenchState;

/// OS-standard double/triple-click timing threshold in milliseconds.
pub(crate) const DOUBLE_CLICK_MS: u64 = 500;
/// OS-standard multi-click drift, edge-scroll margin, and horizontal wheel step tokens.
pub(crate) use crate::workbench_app::chrome::tokens::{
    DOUBLE_CLICK_MAX_DRIFT_PX, EDGE_SCROLL_MARGIN_PX, HORIZONTAL_WHEEL_COLS_PER_STEP,
};
/// Minimum elapsed milliseconds between consecutive drag edge auto-scroll steps.
pub(crate) const EDGE_SCROLL_INTERVAL_MS: u64 = 45;
/// Base semantic node key for the center editor surface matching `emit/editor.rs`.
pub(super) const EDITOR_SURFACE_KEY: NodeKey = NodeKey::from_str("kode/editor/surface");
/// Container key holding emitted visible editor rows (`node.child(10)`).
const EDITOR_LINES_KEY: NodeKey = EDITOR_SURFACE_KEY.child(10);
/// Base child index offset used by `emit/editor.rs` for each 1-based physical row.
const ROW_KEY_BASE: u64 = 100;

/// Multi-click classification emitted by `PointerSelectionState::register_click`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorClickKind {
    Single,
    Double,
    Triple,
}

impl EditorClickKind {
    /// Converts click classification to `WP-ED-1a` `ClickGranularity`.
    pub(crate) const fn click_count(self) -> u8 {
        match self {
            Self::Single => 1,
            Self::Double => 2,
            Self::Triple => 3,
        }
    }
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

/// Self-contained mouse click, `disjoint + pending` drag, multi-cursor, `f64` scrollbar,
/// edge auto-scroll, and IME safety state machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PointerSelectionState {
    click_count: u8,
    last_click_ms: Option<u64>,
    last_click_pos: Option<Point<Px>>,
    dragging: bool,
    drag_mode: DragMode,
    drag_anchor_range: Option<(u64, u64)>,
    pre_drag_snapshot: Option<session::CommittedSelectionSnapshot>,
    pub(super) session: EditorPointerSession,
    pub(crate) secondary_carets: Vec<u64>,
    pub(crate) preferred_x_px: Option<f64>,
    pub(crate) scroll_sub_line_px: f64,
    pub(crate) scrollbar_drag: Option<scrollbar::ActiveScrollbarDrag>,
    pub(crate) column_selection: Option<mouse_modes::ColumnSelectionState>,
    pub(crate) move_text_drag: Option<mouse_modes::MoveTextDragState>,
    pub(crate) inertia: wheel_inertia::WheelInertiaState,
    last_edge_scroll_ms: Option<u64>,
    ime_composing: bool,
}

impl PointerSelectionState {
    /// Creates an idle pointer selection state machine.
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns whether a standard drag selection gesture is active.
    pub(crate) const fn is_dragging_any(&self) -> bool { self.dragging }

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

    /// Clears the sticky vertical pixel goal after horizontal movement or pointer clicks.
    pub(crate) fn reset_preferred_x(&mut self) {
        self.preferred_x_px = None;
    }

    /// Returns whether a pointer press at `(now_ms, pos)` continues the current click chain.
    pub(crate) fn is_within_click_chain(&self, now_ms: u64, pos: Point<Px>) -> bool {
        match (self.last_click_ms, self.last_click_pos) {
            (Some(prev_ms), Some(prev_pos)) if self.click_count > 0 => {
                let elapsed = now_ms.saturating_sub(prev_ms);
                let dx = pos.x.0 - prev_pos.x.0;
                let dy = pos.y.0 - prev_pos.y.0;
                elapsed <= DOUBLE_CLICK_MS
                    && dx.is_finite()
                    && dy.is_finite()
                    && (dx * dx + dy * dy) <= DOUBLE_CLICK_MAX_DRIFT_PX * DOUBLE_CLICK_MAX_DRIFT_PX
            }
            _ => false,
        }
    }

    /// Classifies a pointer-down event as Single, Double, or Triple click (`<= 500ms`, `<= 4px`).
    pub(crate) fn register_click(&mut self, now_ms: u64, pos: Point<Px>) -> EditorClickKind {
        let within_chain = self.is_within_click_chain(now_ms, pos);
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
        self.pre_drag_snapshot = None;
        self.last_edge_scroll_ms = None;
        session::commit_pending_session(self);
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
        self.scrollbar_drag = None;
        self.column_selection = None;
        self.move_text_drag = None;
        self.inertia.cancel();
        let _ = self.session.cancel_pending();
        self.end_drag()
    }

    /// Computes Winc-style distance-scaled edge auto-scroll line delta (`6..=120 lines/s`).
    #[cfg(test)]
    pub(crate) fn edge_scroll_step(&mut self, now_ms: u64, pointer_y: f32, viewport_top: f32, viewport_bottom: f32) -> i64 {
        let row_h = crate::workbench_app::chrome::tokens::EDITOR_ACTUAL_ROW_HEIGHT_PX;
        self.edge_scroll_step_with_row_h(now_ms, pointer_y, viewport_top, viewport_bottom, row_h)
    }

    /// Computes edge auto-scroll delta using the active editor `row_h` in logical pixels.
    pub(crate) fn edge_scroll_step_with_row_h(&mut self, now_ms: u64, pointer_y: f32, viewport_top: f32, viewport_bottom: f32, row_h: f32) -> i64 {
        if !self.dragging || !pointer_y.is_finite() || viewport_bottom <= viewport_top { return 0; }
        let elapsed_ms = match self.last_edge_scroll_ms {
            None => { self.last_edge_scroll_ms = Some(now_ms); EDGE_SCROLL_INTERVAL_MS }
            Some(prev) => {
                let dt = now_ms.saturating_sub(prev);
                if dt < EDGE_SCROLL_INTERVAL_MS { return 0; }
                self.last_edge_scroll_ms = Some(now_ms); dt
            }
        };
        let frac = mouse_modes::compute_edge_scroll_lines(pointer_y, viewport_top, viewport_bottom, EDGE_SCROLL_MARGIN_PX, row_h, elapsed_ms);
        if frac == 0.0 { self.last_edge_scroll_ms = None; 0 }
        else if frac.abs() < 1.0 { if frac > 0.0 { 1 } else { -1 } }
        else { frac.round() as i64 }
    }
}

/// Resolved target beneath a logical `Px` pointer event inside the editor surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum EditorPointerTarget {
    /// Click inside a line's code region with optional shaped byte offset or `RowXLayout` fallback.
    CodeLine {
        line_number: u64,
        byte_in_line: Option<usize>,
        rel_x_px: Option<f64>,
        seg_idx: u16,
    },
    /// Click inside the line-number gutter for a 1-based physical line.
    Gutter { line_number: u64 },
    /// Outside any active editor row.
    Outside,
}

mod hit;
pub(crate) mod mouse_modes;
pub(crate) mod scrollbar;
pub(crate) mod session;
pub(crate) mod wheel_inertia;

pub(crate) use self::hit::{compute_ime_cursor_area, resolve_pointer_target};
pub(crate) use self::hit::resolve_doc_byte;

/// Backwards-compatible pointer-down handler forwarding `shift` with `alt: false`.
#[cfg(test)]
pub(crate) fn handle_pointer_down(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    shift: bool,
    target: EditorPointerTarget,
) -> CaptureRequest {
    handle_pointer_down_with_mods(
        state,
        pointer,
        now_ms,
        pt,
        PointerGestureModifiers { shift, alt: false },
        target,
    )
}

/// Handles mouse down with `Shift` extend, `Alt+Click` multi-cursor, double/triple click,
/// gutter line-select, and `disjoint + pending` snapshot capture for lossless Escape cancel.
pub(crate) fn handle_pointer_down_with_mods(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    mods: PointerGestureModifiers,
    target: EditorPointerTarget,
) -> CaptureRequest {
    if !editor_owns_input(state) {
        return pointer.cancel_on_ime_or_blur();
    }
    if pointer.is_ime_composing() {
        pointer.set_ime_composing(false);
    }
    pointer.reset_preferred_x();
    let Some(byte_offset) = resolve_doc_byte(state, target) else {
        return CaptureRequest::Keep;
    };
    if mods.alt && !mods.shift && matches!(target, EditorPointerTarget::CodeLine { .. }) {
        pointer.reset_click_streak();
        session::toggle_alt_click_caret(state, pointer, byte_offset);
        return CaptureRequest::Keep;
    }
    session::clear_secondary_carets(state, pointer);
    let pre_snapshot = state.controller.try_borrow().ok().map(|c| {
        let vs = c.active_view_state();
        session::CommittedSelectionSnapshot {
            offset: vs.offset,
            selection_anchor: vs.selection_anchor,
        }
    });
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return CaptureRequest::Keep;
    };
    if matches!(target, EditorPointerTarget::Gutter { .. }) {
        pointer.reset_click_streak();
        pointer.pre_drag_snapshot = pre_snapshot;
        let line_range = controller
            .select_line_at_byte(byte_offset)
            .unwrap_or((byte_offset, byte_offset));
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        state.shell.w6.editor_dragging = true;
        return pointer.begin_drag(DragMode::Line, line_range);
    }
    if mods.shift {
        pointer.reset_click_streak();
        pointer.pre_drag_snapshot = pre_snapshot;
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
    let granularity = ClickGranularity::from_click_count(kind.click_count());
    let (mode, anchor_range) = match session::granularity_code(granularity) {
        1 => (
            DragMode::Word,
            controller
                .select_word_at_byte(byte_offset)
                .unwrap_or((byte_offset, byte_offset)),
        ),
        2 => (
            DragMode::Line,
            controller
                .select_line_at_byte(byte_offset)
                .unwrap_or((byte_offset, byte_offset)),
        ),
        _ => {
            controller.place_cursor_at_byte(byte_offset, false);
            (DragMode::Caret, (byte_offset, byte_offset))
        }
    };
    session::begin_pending_session(pointer, "", 0, kind.click_count(), mods);
    pointer.pre_drag_snapshot = pre_snapshot;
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
        let row_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(
            state.shell.settings.v5.font_config.size_px,
        ));
        let scroll_delta = pointer.edge_scroll_step_with_row_h(
            now_ms,
            pt.y.0,
            bounds.origin.y.0,
            bounds.origin.y.0 + bounds.size.height.0,
            row_h,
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
        session::update_pending_session(pointer, "", byte_offset as usize);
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

/// Cancels an in-flight drag on `Escape`, restoring the exact pre-drag committed selection.
pub(crate) fn handle_pointer_cancel_escape(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> (bool, CaptureRequest) {
    if pointer.move_text_drag.take().is_some() || pointer.column_selection.take().is_some() {
        pointer.inertia.cancel();
        return (true, CaptureRequest::Release);
    }
    if pointer.scrollbar_drag.is_some() {
        let cap = scrollbar::handle_scrollbar_cancel(state, pointer);
        return (true, cap);
    }
    if let Some(snapshot) = pointer.pre_drag_snapshot.take()
        && pointer.dragging
    {
        state.shell.w6.editor_dragging = false;
        let cap = pointer.cancel_on_ime_or_blur();
        session::restore_pre_drag_snapshot(state, snapshot);
        return (true, cap);
    }
    if !pointer.secondary_carets.is_empty() {
        session::clear_secondary_carets(state, pointer);
        return (true, CaptureRequest::Keep);
    }
    (false, CaptureRequest::Keep)
}

/// Converges drag, click streak, scrollbar drag, and IME state safely on blur or capture loss.
pub(crate) fn handle_pointer_cancel_or_blur(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> CaptureRequest {
    state.shell.w6.editor_dragging = false;
    let snapshot = pointer.pre_drag_snapshot.take();
    let was_dragging = pointer.dragging;
    let sb_cap = scrollbar::handle_scrollbar_cancel(state, pointer);
    let ed_cap = pointer.cancel_on_ime_or_blur();
    if was_dragging
        && let Some(snap) = snapshot
    {
        session::restore_pre_drag_snapshot(state, snap);
    }
    if sb_cap == CaptureRequest::Release || ed_cap == CaptureRequest::Release {
        CaptureRequest::Release
    } else {
        CaptureRequest::Keep
    }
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

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ed1ab;
#[cfg(test)]
mod tests_p7_mouse;
