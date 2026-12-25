// @author kongweiguang
#![deny(unsafe_code)]

//! Soft-wrap-aware editor row hit-testing and caret rectangle lookup.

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
                        return hit_within_row(ctx, pt, legacy, line_number);
                    }
                }
                break;
            };
            if pt.y.0 >= bounds.origin.y.0 && pt.y.0 < bounds.origin.y.0 + bounds.size.height.0 {
                return hit_within_row(ctx, pt, row_key, line_number);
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
        if let Some(rect) = ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_slice) {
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
fn hit_within_row(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_key: NodeKey,
    line_number: u64,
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
        let byte_in_line = if pt.x.0 >= text_bounds.origin.x.0 + text_bounds.size.width.0 {
            Some(usize::MAX)
        } else {
            ctx.text_hit_test(text_key, pt).map(|c| c.byte_offset())
        };
        return EditorPointerTarget::CodeLine {
            line_number,
            byte_in_line,
        };
    }
    EditorPointerTarget::CodeLine {
        line_number,
        byte_in_line: Some(0),
    }
}
