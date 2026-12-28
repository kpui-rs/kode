// @author kongweiguang
#![deny(unsafe_code)]

//! Soft-wrap-aware editor row hit-testing, `RowXLayout` fallback, and caret rectangle lookup.

use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect};

use super::{EDITOR_LINES_KEY, EDITOR_SURFACE_KEY, EditorPointerTarget, ROW_KEY_BASE};

/// Maximum soft-wrap visual segments probed per logical line during pointer hit-testing.
const MAX_WRAP_SEGMENTS_PER_LINE: u16 = 32;

/// Resolves a window-logical `Px` pointer position into gutter vs code hit target.
///
/// Queries the shared `kode_editor::visual_row_node_key(lines_root, line_number, seg_idx)` so
/// soft-wrapped lines and unwrapped lines hit-test identically without diverging from `emit/editor.rs`.
pub(crate) fn resolve_pointer_target(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    visible_line_numbers: &[u64],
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
        for seg_idx in 0..MAX_WRAP_SEGMENTS_PER_LINE {
            let row_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, seg_idx);
            let row_bounds = ctx
                .node_bounds(LocalNodeKey::semantic(row_key))
                .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(0))));
            let Some(bounds) = row_bounds else {
                if seg_idx == 0 {
                    let legacy = EDITOR_LINES_KEY.child(ROW_KEY_BASE.saturating_add(line_number));
                    if let Some(lb) = ctx.node_bounds(LocalNodeKey::semantic(legacy))
                        && pt.y.0 >= lb.origin.y.0
                        && pt.y.0 < lb.origin.y.0 + lb.size.height.0
                    {
                        return hit_within_row(ctx, pt, legacy, line_number, 0);
                    }
                    // Lines hidden by a collapsed fold emit no row node; continue probing so
                    // visible rows after the fold remain clickable.
                    continue;
                }
                break;
            };
            if pt.y.0 >= bounds.origin.y.0 && pt.y.0 < bounds.origin.y.0 + bounds.size.height.0 {
                return hit_within_row(ctx, pt, row_key, line_number, seg_idx);
            }
        }
    }
    EditorPointerTarget::Outside
}

/// Computes the window-logical caret rectangle for `PlatformCommand::SetImeCursorArea`.
pub(crate) fn compute_ime_cursor_area(
    ctx: &EventCtx<'_>,
    line_number: u64,
    cursor_in_slice: usize,
) -> Option<Rect<Px>> {
    for seg_idx in 0..MAX_WRAP_SEGMENTS_PER_LINE {
        let row_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, seg_idx);
        if let Some(rect) =
            ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_slice)
        {
            return Some(rect);
        }
        if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(5))) {
            return Some(bounds);
        }
    }
    let row_key = EDITOR_LINES_KEY.child(ROW_KEY_BASE.saturating_add(line_number));
    ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_slice)
        .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(5))))
        .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(3))))
}

/// Resolves gutter/chevron/text byte hit inside one already Y-matched visual row node.
///
/// Falls back to `RowXLayout` pixel geometry (`rel_x_px`, `seg_idx`) when shaped text hit-testing
/// is unavailable (headless runs, empty tail click, or wide CJK/tab fallback).
fn hit_within_row(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_key: NodeKey,
    line_number: u64,
    seg_idx: u16,
) -> EditorPointerTarget {
    if let Some(gutter_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(1)))
        && pt.x.0 < gutter_bounds.origin.x.0 + gutter_bounds.size.width.0
    {
        if let Some(chevron_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(8)))
            && pt.x.0 >= chevron_bounds.origin.x.0
            && pt.x.0 < chevron_bounds.origin.x.0 + chevron_bounds.size.width.0
            && pt.y.0 >= chevron_bounds.origin.y.0
            && pt.y.0 < chevron_bounds.origin.y.0 + chevron_bounds.size.height.0
        {
            return EditorPointerTarget::Outside;
        }
        return EditorPointerTarget::Gutter { line_number };
    }
    let text_key = LocalNodeKey::semantic(row_key.child(4));
    if let Some(text_bounds) = ctx.node_bounds(text_key) {
        let rel_x_px = f64::from(pt.x.0 - text_bounds.origin.x.0).max(0.0);
        let has_laid_out_width = text_bounds.size.width.0 > 0.0;
        let byte_in_line =
            if has_laid_out_width && pt.x.0 >= text_bounds.origin.x.0 + text_bounds.size.width.0 {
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
    let rel_x_px = ctx
        .node_bounds(LocalNodeKey::semantic(row_key.child(3)))
        .map(|code_bounds| f64::from(pt.x.0 - code_bounds.origin.x.0).max(0.0));
    EditorPointerTarget::CodeLine {
        line_number,
        byte_in_line: None,
        rel_x_px,
        seg_idx,
    }
}

/// Converts a resolved `EditorPointerTarget` into an authoritative document byte offset.
///
/// Uses `RowXLayout` (`controller.row_byte_at_x`) when shaped `text_hit_test` is unavailable so
/// CJK double-width characters, 4-column tabs, and soft-wrapped segments use half-cell affinity.
pub(crate) fn resolve_doc_byte(
    state: &crate::workbench_app::messages::WorkbenchState,
    target: EditorPointerTarget,
) -> Option<u64> {
    let controller = state.controller.try_borrow().ok()?;
    match target {
        EditorPointerTarget::Outside => None,
        EditorPointerTarget::Gutter { line_number } => controller
            .line_byte_range_for_view(line_number)
            .map(|(start, _)| start),
        EditorPointerTarget::CodeLine {
            line_number,
            byte_in_line,
            rel_x_px,
            seg_idx,
        } => {
            let (start, end) = controller.line_byte_range_for_view(line_number)?;
            let scroll_base = controller.line_scroll_byte_offset(line_number).unwrap_or(0);
            match byte_in_line {
                Some(usize::MAX) => Some(end),
                Some(rel) => {
                    let src_rel = unmap_selected_dot_offset(
                        &controller,
                        line_number,
                        start,
                        end,
                        scroll_base,
                        rel,
                    );
                    Some(
                        start
                            .saturating_add(scroll_base as u64)
                            .saturating_add(src_rel as u64)
                            .min(end),
                    )
                }
                None => {
                    if let Some(rel_x) = rel_x_px {
                        let wrap_cols = state.shell.settings.word_wrap.then(|| {
                            crate::workbench_app::emit::editor_columns_for(
                                state.shell.viewport_width,
                                crate::workbench_app::shell_state::SideDockVisibility {
                                    left: state.shell.left.open,
                                    right: state.shell.right.open,
                                },
                            )
                        });
                        let metrics = controller.editor_row_metrics(wrap_cols);
                        if let Some(rel) = controller.row_byte_at_x(
                            line_number,
                            usize::from(seg_idx),
                            rel_x,
                            metrics,
                        ) {
                            // Fallback `row_byte_at_x` already includes the horizontal scroll slice.
                            return Some(start.saturating_add(rel as u64).min(end));
                        }
                    }
                    Some(start)
                }
            }
        }
    }
}

/// Converts a shaped hit-test byte offset on a line with selection whitespace dots back to source bytes.
fn unmap_selected_dot_offset(
    controller: &crate::workbench_app::controller::KodeWorkbench,
    line_number: u64,
    start: u64,
    end: u64,
    scroll_base: usize,
    disp_rel: usize,
) -> usize {
    let Some((sel_s, sel_e)) = controller.active_view_state().selection_range() else {
        return disp_rel;
    };
    let slice_start = start.saturating_add(scroll_base as u64);
    if sel_e <= slice_start || sel_s >= end {
        return disp_rel;
    }
    let Some(line_text) = controller.line_text_for_view(line_number) else {
        return disp_rel;
    };
    let rel_start = scroll_base.min(line_text.len());
    let slice = &line_text[rel_start..];
    let local_s = sel_s.saturating_sub(slice_start) as usize;
    let local_e = sel_e.saturating_sub(slice_start).min(slice.len() as u64) as usize;
    if local_s >= local_e {
        return disp_rel;
    }
    crate::workbench_app::emit::editor::decorations::unmap_byte_from_whitespace_dots(
        slice,
        disp_rel,
        &[(local_s, local_e)],
    )
}
