// @author kongweiguang
#![deny(unsafe_code)]

//! Unified per-pane pointer hit-testing, IME target lookup, and independent wheel scrolling.

use kode_editor::selection_gesture::PointerGestureModifiers;
use kpui::prelude::{CaptureRequest, EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};

use super::{EditorPointerTarget, PointerSelectionState};
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::emit::editor::split;
use crate::workbench_app::messages::WorkbenchState;

/// Resolved hit target identifying both the owning split `pane_id` and its local target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaneHitResult {
    pub(crate) pane_id: u32,
    pub(crate) surface_key: NodeKey,
    pub(crate) target: EditorPointerTarget,
}

/// Resolves which split pane contains `pt` for wheel routing without altering focus.
#[must_use]
pub(crate) fn resolve_hovered_pane_id(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    pane_ids: &[u32],
) -> Option<u32> {
    for &pane_id in pane_ids {
        let key = split::pane_node_key(pane_id);
        if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(key))
            && pt.x.0 >= bounds.origin.x.0
            && pt.x.0 < bounds.origin.x.0 + bounds.size.width.0
            && pt.y.0 >= bounds.origin.y.0
            && pt.y.0 < bounds.origin.y.0 + bounds.size.height.0
        {
            return Some(pane_id);
        }
    }
    None
}

/// Hit-tests pointer coordinates across ALL split panes using unified per-pane `NodeKey`s.
#[must_use]
pub(crate) fn resolve_pane_pointer_target(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    panes: &[(u32, &[u64])],
) -> Option<PaneHitResult> {
    for &(pane_id, visible_lines) in panes {
        let surface_key = split::pane_surface_key(pane_id);
        let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(surface_key)) else {
            continue;
        };
        if pt.x.0 < bounds.origin.x.0
            || pt.x.0 >= bounds.origin.x.0 + bounds.size.width.0
            || pt.y.0 < bounds.origin.y.0
            || pt.y.0 >= bounds.origin.y.0 + bounds.size.height.0
        {
            continue;
        }
        let lines_key = surface_key.child(10);
        for &line_number in visible_lines {
            for seg_idx in 0..32_u16 {
                let row_key = kode_editor::visual_row_node_key(lines_key, line_number, seg_idx);
                let row_bounds = ctx
                    .node_bounds(LocalNodeKey::semantic(row_key))
                    .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(0))));
                let Some(rb) = row_bounds else {
                    if seg_idx == 0 {
                        continue;
                    }
                    break;
                };
                if pt.y.0 >= rb.origin.y.0 && pt.y.0 < rb.origin.y.0 + rb.size.height.0 {
                    let target = hit_within_pane_row(ctx, pt, row_key, line_number, seg_idx);
                    return Some(PaneHitResult {
                        pane_id,
                        surface_key,
                        target,
                    });
                }
            }
        }
        return Some(PaneHitResult {
            pane_id,
            surface_key,
            target: EditorPointerTarget::Outside,
        });
    }
    None
}

fn hit_within_pane_row(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_key: NodeKey,
    line_number: u64,
    seg_idx: u16,
) -> EditorPointerTarget {
    if let Some(gutter_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(1)))
        && pt.x.0 < gutter_bounds.origin.x.0 + gutter_bounds.size.width.0
    {
        return EditorPointerTarget::Gutter { line_number };
    }
    let text_key = LocalNodeKey::semantic(row_key.child(4));
    if let Some(text_bounds) = ctx.node_bounds(text_key) {
        let rel_x_px = f64::from(pt.x.0 - text_bounds.origin.x.0).max(0.0);
        let byte_in_line = if text_bounds.size.width.0 > 0.0
            && pt.x.0 >= text_bounds.origin.x.0 + text_bounds.size.width.0
        {
            Some(usize::MAX)
        } else {
            ctx.text_hit_test(text_key, pt)
                .map(|caret| caret.byte_offset())
        };
        return EditorPointerTarget::CodeLine {
            line_number,
            byte_in_line,
            rel_x_px: Some(rel_x_px),
            seg_idx,
        };
    }
    EditorPointerTarget::CodeLine {
        line_number,
        byte_in_line: None,
        rel_x_px: None,
        seg_idx,
    }
}

/// Computes the IME caret rectangle inside an arbitrary split pane (`pane_id`).
#[must_use]
pub(crate) fn resolve_pane_ime_cursor_area(
    ctx: &EventCtx<'_>,
    pane_id: u32,
    line_number: u64,
    cursor_in_slice: usize,
) -> Option<Rect<Px>> {
    let lines_key = split::pane_lines_key(pane_id);
    for seg_idx in 0..32_u16 {
        let row_key = kode_editor::visual_row_node_key(lines_key, line_number, seg_idx);
        if let Some(rect) =
            ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_slice)
        {
            return Some(rect);
        }
        if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(3))) {
            return Some(bounds);
        }
        if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(5))) {
            return Some(bounds);
        }
    }
    None
}

/// Resolves a document byte offset for a specific `ViewId` (never assuming `active_view()`).
#[cfg(test)]
#[must_use]
pub(crate) fn resolve_doc_byte_for_view(
    state: &WorkbenchState,
    view_id: kode_core::services::ViewId,
    target: EditorPointerTarget,
) -> Option<u64> {
    let controller = state.controller.try_borrow().ok()?;
    match target {
        EditorPointerTarget::Outside => None,
        EditorPointerTarget::Gutter { line_number } => controller
            .line_byte_range_for_specific_view(view_id, line_number)
            .map(|(start, _)| start),
        EditorPointerTarget::CodeLine {
            line_number,
            byte_in_line,
            ..
        } => {
            let (start, end) = controller.line_byte_range_for_specific_view(view_id, line_number)?;
            let scroll_base = controller
                .line_scroll_byte_offset_for_specific_view(view_id, line_number)
                .unwrap_or(0);
            match byte_in_line {
                Some(usize::MAX) => Some(end),
                Some(rel) => Some(
                    start
                        .saturating_add(scroll_base as u64)
                        .saturating_add(rel as u64)
                        .min(end),
                ),
                None => Some(start),
            }
        }
    }
}

/// Switches active split-group focus to `pane_id` when it is not already focused.
pub(crate) fn focus_pane_group(state: &mut WorkbenchState, pane_id: u32) -> bool {
    let Some(target_group) = EditorGroupId::from_raw(u64::from(pane_id)) else {
        return false;
    };
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    if controller.split_layout().active_group == target_group {
        return false;
    }
    controller.focus_split_group(target_group).is_ok()
}

/// Focuses the clicked split pane and routes pointer-down into that pane's active view.
#[cfg(test)]
pub(crate) fn handle_pane_pointer_down(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    mods: PointerGestureModifiers,
    hit: PaneHitResult,
) -> CaptureRequest {
    handle_pane_pointer_down_with_width(state, pointer, now_ms, pt, mods, hit, None)
}

/// Computes the exact wrapped column budget matching `emit/editor/split/pane_rows.rs`.
fn split_pane_wrap_columns(state: &WorkbenchState, pane_width_px: f32) -> Option<usize> {
    if !state.shell.settings.word_wrap || !pane_width_px.is_finite() || pane_width_px <= 0.0 {
        return None;
    }
    let total_lines = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_tab().map(|t| t.buffer().line_count()))
        .unwrap_or(1);
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        state.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let gutter_w = crate::workbench_app::emit::editor::guides::gutter_width_px(total_lines, cell_w);
    Some(
        ((pane_width_px - gutter_w - 12.0).max(80.0) / cell_w.max(1.0))
            .floor()
            .max(16.0) as usize,
    )
}

/// Focuses the clicked split pane and routes pointer-down using the pane's actual width so
/// word-wrapped continuation clicks land on the exact character column.
pub(crate) fn handle_pane_pointer_down_with_width(
    state: &mut WorkbenchState,
    pointer: &mut PointerSelectionState,
    now_ms: u64,
    pt: Point<Px>,
    mods: PointerGestureModifiers,
    hit: PaneHitResult,
    pane_width_px: Option<f32>,
) -> CaptureRequest {
    let _ = focus_pane_group(state, hit.pane_id);
    let wrap_cols = pane_width_px.and_then(|w| split_pane_wrap_columns(state, w));
    super::handle_pointer_down_with_wrap(state, pointer, now_ms, pt, mods, hit.target, wrap_cols)
}

/// Scrolls the hovered split pane independently without transferring active focus.
#[cfg(test)]
pub(crate) fn handle_pane_wheel(
    state: &mut WorkbenchState,
    pane_id: u32,
    delta_lines: f64,
) -> bool {
    handle_pane_wheel_with_visible(state, pane_id, delta_lines, None)
}

/// Scrolls the hovered split pane independently using `visible_override` when known from layout.
///
/// Using the pane's committed surface height prevents vertical (`Split Down`) panes from clamping
/// scroll prematurely to the full unsplit editor height.
pub(crate) fn handle_pane_wheel_with_visible(
    state: &mut WorkbenchState,
    pane_id: u32,
    delta_lines: f64,
    visible_override: Option<usize>,
) -> bool {
    let Some(group) = EditorGroupId::from_raw(u64::from(pane_id)) else {
        return false;
    };
    let Ok(mut controller) = state.controller.try_borrow_mut() else {
        return false;
    };
    let visible = visible_override
        .unwrap_or_else(|| controller.visible_lines_count().max(1) as usize)
        .max(1);
    controller.scroll_pane_by_lines(group, delta_lines, visible)
}

#[cfg(test)]
#[path = "pane_hit_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pane_parity_tests.rs"]
mod parity_tests;
