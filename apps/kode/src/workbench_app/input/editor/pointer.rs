// @author kongweiguang
#![deny(unsafe_code)]

//! Editor pointer selection state machine (`disjoint + pending`), `RowXLayout` hit-testing,
//! `Alt+Click` multi-cursor toggling, continuous edge auto-scroll, `f64` scrollbar drag, and IME.

use kode_editor::selection_gesture::{ClickGranularity, PointerGestureModifiers};
use kpui::prelude::{CaptureRequest, NodeKey, Point, Px, Rect};

use super::super::filter::editor_owns_input;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::CenterSurfaceInputs;

#[cfg(test)]
pub(crate) use self::state::{DOUBLE_CLICK_MS, EditorClickKind};
pub(crate) use self::state::{DragMode, PointerSelectionState};
/// Horizontal wheel column step for `Shift+Wheel`.
pub(crate) use crate::workbench_app::chrome::tokens::HORIZONTAL_WHEEL_COLS_PER_STEP;
/// Base semantic node key for the center editor surface matching `emit/editor.rs`.
pub(super) const EDITOR_SURFACE_KEY: NodeKey = NodeKey::from_str("kode/editor/surface");
/// Container key holding emitted visible editor rows (`node.child(10)`).
const EDITOR_LINES_KEY: NodeKey = EDITOR_SURFACE_KEY.child(10);
/// Base child index offset used by `emit/editor.rs` for each 1-based physical row.
const ROW_KEY_BASE: u64 = 100;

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

#[cfg(test)]
mod e2_tests;
mod hit;
mod inlay_hit;
pub(crate) mod mouse_modes;
pub(crate) mod p7_gesture;
pub(crate) mod scrollbar;
pub(crate) mod session;
pub(crate) mod state;
pub(crate) mod wheel_inertia;

pub(crate) mod pane_hit;
pub(crate) use self::hit::resolve_doc_byte;
pub(crate) use self::hit::{compute_ime_cursor_area, resolve_pointer_target};
pub(crate) use self::inlay_hit::resolve_pointer_target_with_state;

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
    handle_pointer_down_with_wrap(state, pointer, now_ms, pt, mods, target, None)
}

/// Handles mouse down with an optional explicit wrap column budget for split panes.
pub(crate) fn handle_pointer_down_with_wrap(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    mods: PointerGestureModifiers,
    target: EditorPointerTarget,
    wrap_cols_override: Option<usize>,
) -> CaptureRequest {
    pointer.inertia.cancel();
    if !editor_owns_input(state) {
        return pointer.cancel_on_ime_or_blur();
    }
    if pointer.is_ime_composing() { pointer.set_ime_composing(false); }
    pointer.reset_preferred_x();
    let Some(byte_offset) = hit::resolve_doc_byte_with_wrap_cols(state, target, wrap_cols_override) else {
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
        drop(controller);
        session::mark_capture_owner(state, pointer);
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
        drop(controller);
        session::mark_capture_owner(state, pointer);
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
    drop(controller);
    session::mark_capture_owner(state, pointer);
    pointer.begin_drag(mode, anchor_range)
}

/// Extends active drag selection and applies elapsed-time fractional edge auto-scroll.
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
    let mut target = target;
    if let Some(bounds) = viewport_bounds {
        let row_h = state
            .controller
            .try_borrow()
            .ok()
            .map_or(20.0, |c| c.editor_row_height_px());
        let delta_px = pointer.edge_scroll_delta_px(
            now_ms,
            pt.y.0,
            bounds.origin.y.0,
            bounds.origin.y.0 + bounds.size.height.0,
            row_h,
        );
        if delta_px != 0.0 {
            let old_line = state
                .controller
                .try_borrow()
                .ok()
                .map_or(0, |c| c.active_view_state().scroll_line);
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                let visible = controller.visible_lines_count().max(1);
                let (changed, _) = controller.scroll_active_by_px(delta_px, visible);
                if changed && !state.shell.preview_active {
                    let _ = controller.sync_preview_from_source();
                }
            }
            let new_line = state
                .controller
                .try_borrow()
                .ok()
                .map_or(old_line, |c| c.active_view_state().scroll_line);
            if let EditorPointerTarget::CodeLine {
                line_number,
                rel_x_px,
                seg_idx,
                ..
            } = target
            {
                let shift = new_line as i64 - old_line as i64;
                target = EditorPointerTarget::CodeLine {
                    line_number: (line_number as i64 + shift).max(1) as u64,
                    byte_in_line: None,
                    rel_x_px,
                    seg_idx,
                };
            }
        }
    }
    if let Some(byte_offset) = resolve_doc_byte(state, target)
        && let Ok(mut controller) = state.controller.try_borrow_mut()
    {
        session::update_pending_session(pointer, "", byte_offset as usize);
        controller.extend_drag_selection_by_mode(byte_offset, mode.code(), anchor_range);
    }
    session::sync_scroll_mirrors(state, pointer);
    CaptureRequest::Keep
}

/// Completes a drag selection gesture and releases pointer capture.
pub(crate) fn handle_pointer_up(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> CaptureRequest {
    state.shell.w6.editor_dragging = false;
    let cap = pointer.end_drag();
    session::sync_scroll_mirrors(state, pointer);
    cap
}

/// Cancels an in-flight drag on `Escape`, restoring the exact pre-drag committed selection.
pub(crate) fn handle_pointer_cancel_escape(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> (bool, CaptureRequest) {
    if p7_gesture::cancel_p7_gesture(state, pointer) {
        pointer.inertia.cancel();
        return (true, CaptureRequest::Release);
    }
    if pointer.scrollbar_drag.is_some() {
        let cap = scrollbar::handle_scrollbar_cancel(state, pointer);
        return (true, cap);
    }
    if let Some(snapshot) = pointer.pre_drag_snapshot.take()
        && pointer.is_dragging_any()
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
    let was_dragging = pointer.is_dragging_any() || pointer.move_text_drag.is_some();
    let sb_cap = scrollbar::handle_scrollbar_cancel(state, pointer);
    let _ = p7_gesture::cancel_p7_gesture(state, pointer);
    let ed_cap = pointer.cancel_on_ime_or_blur();
    if was_dragging && let Some(snap) = snapshot {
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
///
/// This is pointer-driven: it scrolls whenever the center editor is the visible surface and a
/// real document is active, regardless of whether the Explorer tree or a panel holds keyboard
/// focus. Pointer-region gating (so a wheel over the Explorer never scrolls the editor) lives in
/// `pointer_bridge::wheel_route`.
pub(crate) fn handle_horizontal_wheel(state: &mut WorkbenchState, delta_y: f32) -> bool {
    if !delta_y.is_finite() || delta_y == 0.0 {
        return false;
    }
    let (diff_active, has_preview_snapshot, has_document) =
        state
            .controller
            .try_borrow()
            .map_or((true, true, false), |controller| {
                (
                    controller.is_diff_toolbar_active(),
                    controller.has_preview_snapshot(),
                    controller.has_active_editor_document(),
                )
            });
    if !has_document
        || !state.shell.is_editor_input_active(CenterSurfaceInputs {
            diff_active,
            has_preview_snapshot,
        })
    {
        return false;
    }
    let lines = f64::from(delta_y) / wheel_inertia::WHEEL_PX_PER_LINE;
    let steps = lines.clamp(-8.0, 8.0);
    let cols = (steps * f64::from(HORIZONTAL_WHEEL_COLS_PER_STEP)).round() as i64;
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
