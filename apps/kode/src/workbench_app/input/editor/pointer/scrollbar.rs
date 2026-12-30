// @author kongweiguang
#![deny(unsafe_code)]

//! Precision `f64` editor scrollbar hit-testing, grab-offset-preserving thumb dragging,
//! and track-click paging powered by `kode_editor::scroll_anchor`.

use kode_editor::scroll_anchor::{
    ScrollbarConfig, ScrollbarDragState, ScrollbarThumb, TrackClickOutcome,
    compute_scrollbar_thumb, drag_pointer_to_scroll, track_click_to_scroll,
};
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, Point, Px, Rect};

use super::EDITOR_SURFACE_KEY;
use super::PointerSelectionState;
use crate::workbench_app::messages::WorkbenchState;

/// Child index matching `emit/editor/row_chrome.rs` (`node.child(30)`).
const EDITOR_SCROLLBAR_TRACK_CHILD: u64 = 30;

/// Returns the active editor row height in `f64` logical pixels for scrollbar thumb math.
fn row_height_f64(state: &WorkbenchState) -> f64 {
    state
        .controller
        .try_borrow()
        .ok()
        .map(|c| f64::from(c.editor_row_height_px()))
        .unwrap_or_else(|| {
            f64::from(crate::workbench_app::shell_state::code_font_line_height_px(
                state.shell.settings.font_size,
            ))
        })
        .max(1.0)
}

/// Active `f64` thumb drag session anchored to the editor scrollbar track geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ActiveScrollbarDrag {
    pub(crate) drag: ScrollbarDragState,
    pub(crate) thumb: ScrollbarThumb,
    pub(crate) track_origin_y_px: f64,
    pub(crate) visible_lines: u64,
}

/// Computes the editor vertical `ScrollbarThumb` using `f64` precision for files of any size.
#[cfg(test)]
#[must_use]
pub(crate) fn compute_editor_scrollbar_thumb(
    scroll_line: u64,
    sub_line_px: f64,
    visible_lines: u64,
    total_lines: u64,
    track_height_px: f64,
) -> Option<ScrollbarThumb> {
    let row_h = f64::from(crate::theme::metrics::code_line_height_px(
        crate::workbench_app::chrome::tokens::CODE_FONT,
    ));
    compute_editor_scrollbar_thumb_with_row_height(
        scroll_line,
        sub_line_px,
        visible_lines,
        total_lines,
        track_height_px,
        row_h,
    )
}

/// Computes the editor vertical `ScrollbarThumb` for an explicit live row height in `f64`.
#[must_use]
pub(crate) fn compute_editor_scrollbar_thumb_with_row_height(
    scroll_line: u64,
    sub_line_px: f64,
    visible_lines: u64,
    total_lines: u64,
    track_height_px: f64,
    row_height_px: f64,
) -> Option<ScrollbarThumb> {
    let visible = visible_lines.max(1);
    if total_lines <= visible || !track_height_px.is_finite() || track_height_px <= 24.0 {
        return None;
    }
    let row_h = if row_height_px.is_finite() && row_height_px > 0.0 {
        row_height_px
    } else {
        f64::from(crate::theme::metrics::code_line_height_px(
            crate::workbench_app::chrome::tokens::CODE_FONT,
        ))
    };
    let content_h = (total_lines as f64) * row_h;
    let viewport_h = (visible as f64) * row_h;
    let max_scroll = ((total_lines - visible) as f64) * row_h;
    let current_scroll =
        ((scroll_line as f64) * row_h + sub_line_px.max(0.0)).clamp(0.0, max_scroll);
    compute_scrollbar_thumb(
        current_scroll,
        content_h,
        viewport_h,
        max_scroll,
        track_height_px,
        ScrollbarConfig::default(),
    )
}

/// Returns the committed layout bounds of the editor overlay scrollbar track, if visible.
#[must_use]
pub(crate) fn editor_scrollbar_track_bounds(ctx: &EventCtx<'_>) -> Option<Rect<Px>> {
    let track_key = EDITOR_SURFACE_KEY.child(EDITOR_SCROLLBAR_TRACK_CHILD);
    ctx.node_bounds(LocalNodeKey::semantic(track_key))
}

/// Handles pointer-down on the editor scrollbar track or thumb.
///
/// Returns `Some(capture)` when the click landed inside the scrollbar track, or `None`
/// so normal editor hit-testing proceeds.
pub(crate) fn handle_scrollbar_down(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) -> Option<CaptureRequest> {
    let bounds = editor_scrollbar_track_bounds(ctx)?;
    if !rect_contains(bounds, pt) {
        return None;
    }
    let track_h = f64::from(bounds.size.height.0);
    let track_origin_y = f64::from(bounds.origin.y.0);
    let rel_y = f64::from(pt.y.0) - track_origin_y;
    let (scroll_line, visible_lines, total_lines) = {
        let controller = state.controller.try_borrow().ok()?;
        let vs = controller.active_view_state();
        (
            vs.scroll_line,
            controller.visible_lines_count().max(1),
            controller.active_display_row_count(),
        )
    };
    let row_h = row_height_f64(state);
    let current_scroll_px = (scroll_line as f64) * row_h + pointer.scroll_sub_line_px.max(0.0);
    let thumb = compute_editor_scrollbar_thumb_with_row_height(
        scroll_line,
        pointer.scroll_sub_line_px,
        visible_lines,
        total_lines,
        track_h,
        row_h,
    )?;
    match track_click_to_scroll(
        rel_y,
        current_scroll_px,
        (visible_lines as f64) * row_h,
        thumb,
    ) {
        TrackClickOutcome::OnThumb => {
            pointer.scrollbar_drag = Some(ActiveScrollbarDrag {
                drag: ScrollbarDragState::begin(rel_y, thumb, current_scroll_px),
                thumb,
                track_origin_y_px: track_origin_y,
                visible_lines,
            });
            super::session::mark_capture_owner(state, pointer);
            Some(CaptureRequest::Start)
        }
        TrackClickOutcome::PageBack(target_px) | TrackClickOutcome::PageForward(target_px) => {
            apply_scroll_top_px(state, pointer, target_px, visible_lines);
            Some(CaptureRequest::Keep)
        }
    }
}

/// Updates editor vertical scroll position while dragging the scrollbar thumb.
pub(crate) fn handle_scrollbar_move(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    pt: Point<Px>,
) -> CaptureRequest {
    let Some(active) = pointer.scrollbar_drag else {
        return CaptureRequest::Keep;
    };
    let rel_y = f64::from(pt.y.0) - active.track_origin_y_px;
    let target_px = drag_pointer_to_scroll(rel_y, active.thumb, active.drag);
    apply_scroll_top_px(state, pointer, target_px, active.visible_lines);
    CaptureRequest::Keep
}

/// Completes an active scrollbar thumb drag and releases pointer capture.
pub(crate) fn handle_scrollbar_up(pointer: &mut PointerSelectionState) -> CaptureRequest {
    if pointer.scrollbar_drag.take().is_some() {
        if !pointer.has_active_capture() {
            pointer.capture_view_raw = None;
        }
        CaptureRequest::Release
    } else {
        CaptureRequest::Keep
    }
}

/// Cancels an active scrollbar thumb drag and restores the initial pre-drag scroll offset.
pub(crate) fn handle_scrollbar_cancel(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
) -> CaptureRequest {
    let Some(active) = pointer.scrollbar_drag.take() else {
        return CaptureRequest::Keep;
    };
    apply_scroll_top_px(
        state,
        pointer,
        active.drag.initial_scroll_px,
        active.visible_lines,
    );
    CaptureRequest::Release
}

fn apply_scroll_top_px(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    target_px: f64,
    visible_lines: u64,
) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let (_, sub_px) = controller.scroll_active_to_top_px(target_px, visible_lines);
        pointer.scroll_sub_line_px = sub_px;
        state.shell.editor_scroll_line = controller.active_view_state().scroll_line;
        state.shell.w6.editor_scroll_sub_line_px = sub_px;
    }
}

fn rect_contains(rect: Rect<Px>, pt: Point<Px>) -> bool {
    pt.x.0 >= rect.origin.x.0
        && pt.x.0 < rect.origin.x.0 + rect.size.width.0
        && pt.y.0 >= rect.origin.y.0
        && pt.y.0 < rect.origin.y.0 + rect.size.height.0
}
