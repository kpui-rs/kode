// @author kongweiguang
#![deny(unsafe_code)]

//! Inlay-hint-aware pointer hit-testing extracted from `hit.rs` to stay well under 500 lines.

use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px};

use super::{EDITOR_LINES_KEY, EditorPointerTarget};
use crate::workbench_app::messages::WorkbenchState;

/// Resolves a window-logical `Px` pointer position into gutter vs code hit target, accounting
/// for inline LSP inlay hint pills when present on the target row.
///
/// Takes the zero-overhead [`super::resolve_pointer_target`] fast path whenever no inlay hints
/// are cached.
pub(crate) fn resolve_pointer_target_with_state(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    visible_line_numbers: &[u64],
) -> EditorPointerTarget {
    if state.lsp_bridge.intel().inlay_hints.is_empty() {
        return super::resolve_pointer_target(ctx, pt, visible_line_numbers);
    }
    let target = super::resolve_pointer_target(ctx, pt, visible_line_numbers);
    let EditorPointerTarget::CodeLine {
        line_number,
        seg_idx,
        ..
    } = target
    else {
        return target;
    };
    let hints = state.lsp_bridge.intel().inlay_hints_for_line(line_number);
    if hints.is_empty() {
        return target;
    }
    let row_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, seg_idx);
    let inlay_root = crate::workbench_app::emit::editor::inlay_hints::inlay_root_key(row_key);
    if ctx.node_bounds(LocalNodeKey::semantic(inlay_root)).is_none() {
        return target;
    }
    let Ok(controller) = state.controller.try_borrow() else {
        return target;
    };
    let Some(full_text) = controller.line_text_for_view(line_number) else {
        return target;
    };
    let scroll_base = controller
        .line_scroll_byte_offset(line_number)
        .unwrap_or(0)
        .min(full_text.len());
    let slice_text = &full_text[scroll_base..];
    hit_within_inlay_row(
        ctx,
        pt,
        row_key,
        line_number,
        seg_idx,
        &full_text,
        scroll_base,
        slice_text,
        &hints,
    )
    .unwrap_or(target)
}

/// Hit-tests alternating source segments and inline inlay hint pills inside a row's laid-out bounds.
#[allow(
    clippy::too_many_arguments,
    reason = "Direct unpacked geometry avoids intermediate allocations"
)]
fn hit_within_inlay_row(
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_key: NodeKey,
    line_number: u64,
    seg_idx: u16,
    full_line_text: &str,
    slice_byte_start: usize,
    slice_text: &str,
    hints: &[&kode_lsp::InlayHintItem],
) -> Option<EditorPointerTarget> {
    use crate::workbench_app::emit::editor::inlay_hints::{
        InlineSegment, MAX_INLINE_INLAY_HINTS, inlay_hint_node_key, inlay_seg_node_key,
        split_slice_with_inlay_hints,
    };
    let segments = split_slice_with_inlay_hints(
        full_line_text,
        slice_text,
        slice_byte_start,
        hints,
        MAX_INLINE_INLAY_HINTS,
    );
    if segments.is_empty() {
        return None;
    }
    let seg0_bounds = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(4)));
    let origin_x = seg0_bounds.map_or(0.0, |b| b.origin.x.0);
    let rel_x_px = Some(f64::from(pt.x.0 - origin_x).max(0.0));
    let mut last_right = origin_x;
    for seg in &segments {
        match seg {
            InlineSegment::Text {
                seg_ordinal,
                byte_start,
                text,
                ..
            } => {
                let key = LocalNodeKey::semantic(inlay_seg_node_key(row_key, *seg_ordinal));
                let Some(b) = ctx.node_bounds(key) else {
                    continue;
                };
                let right = b.origin.x.0 + b.size.width.0;
                last_right = last_right.max(right);
                if pt.x.0 < right || text.is_empty() && pt.x.0 <= b.origin.x.0 {
                    let local = ctx.text_hit_test(key, pt).map_or(0, |c| c.byte_offset());
                    return Some(EditorPointerTarget::CodeLine {
                        line_number,
                        byte_in_line: Some(byte_start.saturating_add(local.min(text.len()))),
                        rel_x_px,
                        seg_idx,
                    });
                }
            }
            InlineSegment::Hint {
                hint_index,
                anchor_byte,
                ..
            } => {
                let key = LocalNodeKey::semantic(inlay_hint_node_key(row_key, *hint_index));
                let Some(b) = ctx.node_bounds(key) else {
                    continue;
                };
                let right = b.origin.x.0 + b.size.width.0;
                last_right = last_right.max(right);
                if pt.x.0 < right {
                    return Some(EditorPointerTarget::CodeLine {
                        line_number,
                        byte_in_line: Some(*anchor_byte),
                        rel_x_px,
                        seg_idx,
                    });
                }
            }
        }
    }
    if pt.x.0 >= last_right {
        return Some(EditorPointerTarget::CodeLine {
            line_number,
            byte_in_line: Some(usize::MAX),
            rel_x_px,
            seg_idx,
        });
    }
    None
}
