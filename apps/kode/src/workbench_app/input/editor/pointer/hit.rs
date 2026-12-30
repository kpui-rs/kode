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
    compute_ime_cursor_area_for_segment(ctx, line_number, 0, cursor_in_slice)
}

/// Computes the window-logical caret rectangle inside a specific visual soft-wrap segment.
///
/// Resolves `seg_idx` directly against `kode_editor::visual_row_node_key(EDITOR_LINES_KEY,
/// line_number, seg_idx)` so soft-wrapped lines with `seg_idx > 0` anchor the IME candidate
/// window to the continuation row rather than segment 0.
pub(crate) fn compute_ime_cursor_area_for_segment(
    ctx: &EventCtx<'_>,
    line_number: u64,
    seg_idx: u16,
    cursor_in_segment: usize,
) -> Option<Rect<Px>> {
    let row_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, seg_idx);
    if let Some(rect) =
        ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_segment)
    {
        return Some(rect);
    }
    if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(5))) {
        return Some(bounds);
    }
    if seg_idx > 0 {
        // Fallback probe across earlier/later segments if the exact node was clipped.
        for probe in 0..MAX_WRAP_SEGMENTS_PER_LINE {
            let probe_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, probe);
            if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(probe_key.child(5))) {
                return Some(bounds);
            }
        }
    }
    let row_key = EDITOR_LINES_KEY.child(ROW_KEY_BASE.saturating_add(line_number));
    ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_segment)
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
/// Accounts for soft-wrapped segment bases (`seg_idx > 0`) and segment-end clicks when
/// `word_wrap` is enabled, and falls back to `visual_col_to_doc_byte` / `RowXLayout` when
/// shaped `text_hit_test` is unavailable.
pub(crate) fn resolve_doc_byte(
    state: &crate::workbench_app::messages::WorkbenchState,
    target: EditorPointerTarget,
) -> Option<u64> {
    resolve_doc_byte_with_wrap_cols(state, target, None)
}

/// Converts a resolved `EditorPointerTarget` into an authoritative document byte offset using an
/// explicit `wrap_cols_override` when clicking inside a width-constrained split pane.
pub(crate) fn resolve_doc_byte_with_wrap_cols(
    state: &crate::workbench_app::messages::WorkbenchState,
    target: EditorPointerTarget,
    wrap_cols_override: Option<usize>,
) -> Option<u64> {
    let controller = state.controller.try_borrow().ok()?;
    let wrap_cols = state.shell.settings.word_wrap.then(|| {
        wrap_cols_override.unwrap_or_else(|| {
            let docks = crate::workbench_app::shell_state::effective_side_docks(
                state.shell.viewport_width,
                crate::workbench_app::shell_state::SideDockVisibility {
                    left: state.shell.left.open,
                    right: state.shell.right.open,
                },
            );
            crate::workbench_app::emit::editor_columns_for(state.shell.viewport_width, docks)
        })
    });
    let tab_width = usize::from(state.shell.settings.tab_size.max(1));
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
            if let Some(cols) = wrap_cols {
                return Some(resolve_wrapped_doc_byte(
                    &controller,
                    line_number,
                    start,
                    end,
                    cols,
                    tab_width,
                    seg_idx,
                    byte_in_line,
                    rel_x_px,
                ));
            }
            let hints = state.lsp_bridge.intel().inlay_hints_for_line(line_number);
            resolve_unwrapped_doc_byte(
                &controller,
                line_number,
                start,
                end,
                seg_idx,
                byte_in_line,
                rel_x_px,
                &hints,
            )
        }
    }
}

/// Resolves a hit-test inside a soft-wrapped visual segment (`seg_idx >= 0`).
#[allow(
    clippy::too_many_arguments,
    reason = "Direct field unpacking avoids allocating an intermediate hit struct on pointer moves"
)]
fn resolve_wrapped_doc_byte(
    controller: &crate::workbench_app::controller::KodeWorkbench,
    line_number: u64,
    start: u64,
    end: u64,
    cols: usize,
    tab_width: usize,
    seg_idx: u16,
    byte_in_line: Option<usize>,
    rel_x_px: Option<f64>,
) -> u64 {
    let line_text = controller
        .line_text_for_view(line_number)
        .unwrap_or_default();
    let breaks = kode_editor::view::word_wrap::compute_word_wrap_breaks(
        &line_text,
        cols.max(1),
        tab_width,
    );
    let seg_range = breaks.range_of_seg(usize::from(seg_idx), line_text.len());
    let rel_in_line = match byte_in_line {
        Some(usize::MAX) => seg_range.end,
        Some(rel) => kode_editor::view::word_wrap::visual_to_doc_byte(
            &line_text,
            &breaks,
            usize::from(seg_idx),
            rel,
        ),
        None => {
            if let Some(rel_x) = rel_x_px {
                let metrics = controller.editor_row_metrics(Some(cols));
                let cell_w = metrics.cell_width_px.max(1.0);
                let target_col = (rel_x.max(0.0) / cell_w).round() as usize;
                // Wrapped segments are emitted flush-left without virtual continuation indent.
                let indent_offset = breaks.indent_cells_of_seg(usize::from(seg_idx));
                kode_editor::view::word_wrap::visual_col_to_doc_byte(
                    &line_text,
                    &breaks,
                    usize::from(seg_idx),
                    target_col.saturating_add(indent_offset),
                    tab_width,
                )
            } else {
                seg_range.start
            }
        }
    };
    start.saturating_add(rel_in_line as u64).min(end)
}

/// Resolves a hit-test inside an unwrapped horizontally scrolled line.
#[allow(clippy::too_many_arguments, reason = "Direct unpacked coordinates avoid intermediate wrapper allocations")]
fn resolve_unwrapped_doc_byte(
    controller: &crate::workbench_app::controller::KodeWorkbench,
    line_number: u64,
    start: u64,
    end: u64,
    seg_idx: u16,
    byte_in_line: Option<usize>,
    rel_x_px: Option<f64>,
    inlay_hints: &[&kode_lsp::InlayHintItem],
) -> Option<u64> {
    let scroll_base = controller.line_scroll_byte_offset(line_number).unwrap_or(0);
    match byte_in_line {
        Some(usize::MAX) => Some(end),
        Some(rel) => {
            let src_rel =
                unmap_selected_dot_offset(controller, line_number, start, end, scroll_base, rel);
            Some(
                start
                    .saturating_add(scroll_base as u64)
                    .saturating_add(src_rel as u64)
                    .min(end),
            )
        }
        None => {
            if let Some(rel_x) = rel_x_px {
                let metrics = controller.editor_row_metrics(None);
                if !inlay_hints.is_empty()
                    && let Some(full_text) = controller.line_text_for_view(line_number)
                {
                    let clamped_scroll = scroll_base.min(full_text.len());
                    let slice = &full_text[clamped_scroll..];
                    let rel = crate::workbench_app::emit::editor::inlay_hints::visual_x_to_source_byte(
                        slice,
                        rel_x,
                        inlay_hints,
                        metrics,
                    );
                    return Some(start.saturating_add(clamped_scroll.saturating_add(rel) as u64).min(end));
                }
                if let Some(rel) =
                    controller.row_byte_at_x(line_number, usize::from(seg_idx), rel_x, metrics)
                {
                    return Some(start.saturating_add(rel as u64).min(end));
                }
            }
            Some(start)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kpui::prelude::WindowId;

    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::messages::WorkbenchState;

    #[test]
    fn dd06_word_wrap_resolve_doc_byte_handles_seg_idx_gt_0_and_segment_end() {
        let long = format!("{} {} {}", "alpha".repeat(12), "beta".repeat(12), "gamma".repeat(12));
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-dd06-hit-{nanos}"));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        fs::write(dir.join("doc.txt"), &long).unwrap_or_else(|e| panic!("write: {e}"));
        let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("doc.txt").unwrap_or_else(|e| panic!("open: {e}"));
        let win = WindowId::new(1, std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nz")));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), win);
        state.shell.settings.word_wrap = true;
        state.shell.viewport_width = 640.0;

        let cols = crate::workbench_app::emit::editor_columns_for(
            state.shell.viewport_width,
            crate::workbench_app::shell_state::SideDockVisibility {
                left: state.shell.left.open,
                right: state.shell.right.open,
            },
        );
        let breaks = kode_editor::view::word_wrap::compute_word_wrap_breaks(&long, cols, 4);
        assert!(breaks.rows() >= 2);
        let seg0 = breaks.range_of_seg(0, long.len());
        let seg1 = breaks.range_of_seg(1, long.len());

        let hit_seg1 = resolve_doc_byte(
            &state,
            EditorPointerTarget::CodeLine {
                line_number: 1,
                byte_in_line: Some(2),
                rel_x_px: Some(16.0),
                seg_idx: 1,
            },
        );
        assert_eq!(hit_seg1, Some((seg1.start + 2) as u64));

        let hit_seg0_end = resolve_doc_byte(
            &state,
            EditorPointerTarget::CodeLine {
                line_number: 1,
                byte_in_line: Some(usize::MAX),
                rel_x_px: Some(900.0),
                seg_idx: 0,
            },
        );
        assert_eq!(hit_seg0_end, Some(seg0.end as u64));
        let _ = fs::remove_dir_all(&dir);
    }
}
