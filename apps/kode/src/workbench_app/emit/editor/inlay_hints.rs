// @author kongweiguang
#![deny(unsafe_code)]

//! True inline LSP inlay hint node keys and `SlotWriter` pill emission.
//!
//! When a line carries no visible inlay hints (including the default LSP-off mode and `perf_20000`),
//! callers take the zero-allocation single-node fast path on `row_node.child(4)` untouched.

#[path = "inlay_hints/layout.rs"]
mod layout;

use kode_lsp::InlayHintItem;
use kpui::prelude::{NodeKey, SlotWriter, TextHighlight, TextHighlightKind};

#[cfg(test)]
pub(crate) use self::layout::{
    HintPadding, format_inlay_hint_label, hint_total_width_px, source_byte_to_visual_x,
    split_line_with_inlay_hints, utf16_col_to_byte_offset,
};
pub(crate) use self::layout::{
    INLAY_GAP_PX, INLAY_PILL_BORDER_X_PX, INLAY_PILL_PAD_X_PX, InlineSegment,
    MAX_INLINE_INLAY_HINTS, segment_for_source_byte, split_slice_with_inlay_hints,
    visual_x_to_source_byte,
};
use self::layout::{
    ResolvedHint, build_segments_from_resolved, format_inlay_hint_label as format_label,
    hint_has_leading_gap, hint_has_trailing_gap, snap_char_boundary,
    utf16_col_to_byte_offset as col_to_byte,
};
use super::helpers::{emit_styled_text_with_selection, remap_spans};
use super::highlight_styles::EditorHighlightStyles;
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::model::SyntaxSpanView;

/// Child index on a visual editor row holding inline inlay segments after segment 0.
const INLAY_ROOT_CHILD: u64 = 6;
/// Child base inside `inlay_root` for source text segments (`seg_ordinal >= 1`).
const INLAY_SEG_KEY_BASE: u64 = 100;
/// Child base inside `inlay_root` for hint pill containers (`hint_index`).
const INLAY_HINT_KEY_BASE: u64 = 200;
/// Child base inside `inlay_root` for optional leading gap spacers.
const INLAY_LEAD_GAP_BASE: u64 = 400;
/// Child base inside `inlay_root` for optional trailing gap spacers.
const INLAY_TRAIL_GAP_BASE: u64 = 600;

/// Returns the container `NodeKey` wrapping inline hints and continuation segments for a row.
#[inline]
#[must_use]
pub(crate) const fn inlay_root_key(row_node: NodeKey) -> NodeKey {
    row_node.child(INLAY_ROOT_CHILD)
}

/// Returns the text `NodeKey` for source segment `seg_ordinal` (`0` reuses `row_node.child(4)`).
#[inline]
#[must_use]
pub(crate) const fn inlay_seg_node_key(row_node: NodeKey, seg_ordinal: usize) -> NodeKey {
    if seg_ordinal == 0 {
        row_node.child(4)
    } else {
        inlay_root_key(row_node).child(INLAY_SEG_KEY_BASE + seg_ordinal as u64)
    }
}

/// Returns the pill container `NodeKey` for inline hint `hint_index`.
#[inline]
#[must_use]
pub(crate) const fn inlay_hint_node_key(row_node: NodeKey, hint_index: usize) -> NodeKey {
    inlay_root_key(row_node).child(INLAY_HINT_KEY_BASE + hint_index as u64)
}

/// Bundled inputs for emitting one row with optional inline inlay hint pill splitting.
pub(crate) struct InlineInlayRow<'a> {
    pub(crate) row_node: NodeKey,
    pub(crate) line_number: u64,
    pub(crate) full_line_text: &'a str,
    pub(crate) slice_byte_start: usize,
    pub(crate) raw_slice_text: &'a str,
    pub(crate) display_text: &'a str,
    pub(crate) display_spans: &'a [SyntaxSpanView],
    pub(crate) base_highlights: &'a [TextHighlight],
    pub(crate) carets: &'a [TextHighlight],
    pub(crate) selection_ranges: &'a [(usize, usize)],
    pub(crate) syntax: &'a SyntaxStyles,
    pub(crate) hl_styles: &'a EditorHighlightStyles,
    pub(crate) ws_ranges: Option<&'a [(usize, usize)]>,
}

/// Emits alternating syntax runs and inlay pills when hints exist on `line_number`.
///
/// Fast-paths straight out with `false` (zero allocations) when LSP hints are empty.
pub(crate) fn try_emit_row_for_context(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: InlineInlayRow<'_>,
) -> bool {
    let Some(bridge) = context.lsp_bridge else {
        return false;
    };
    if bridge.intel().inlay_hints.is_empty() {
        return false;
    }
    let hints = bridge.intel().inlay_hints_for_line(row.line_number);
    if hints.is_empty() {
        return false;
    }
    try_emit_row_with_inline_inlays(writer, &hints, row)
}

/// Emits alternating syntax-highlighted code runs and subtle inline inlay pills when hints hit
/// the visible slice; returns `false` with zero extra nodes when no hint intersects the slice.
pub(crate) fn try_emit_row_with_inline_inlays(
    writer: &mut SlotWriter,
    hints: &[&InlayHintItem],
    row: InlineInlayRow<'_>,
) -> bool {
    let resolved = resolve_display_hints(hints, &row);
    if resolved.is_empty() {
        return false;
    }
    let combined = combine_row_highlights(&row);
    let segments = build_segments_from_resolved(row.display_text, resolved);
    emit_segments_to_writer(writer, &segments, &combined, &row);
    true
}

/// Resolves and stably sorts inlay hints intersecting the visible row slice.
fn resolve_display_hints(hints: &[&InlayHintItem], row: &InlineInlayRow<'_>) -> Vec<ResolvedHint> {
    let raw_slice_end = row.slice_byte_start.saturating_add(row.raw_slice_text.len());
    let mut resolved = Vec::with_capacity(hints.len().min(MAX_INLINE_INLAY_HINTS));
    for hint in hints {
        if hint.label.is_empty() {
            continue;
        }
        let full_anchor = col_to_byte(row.full_line_text, hint.col);
        if full_anchor < row.slice_byte_start || full_anchor > raw_slice_end {
            continue;
        }
        let raw_local = snap_char_boundary(row.raw_slice_text, full_anchor - row.slice_byte_start);
        let disp_anchor = match row.ws_ranges {
            Some(ranges) => super::decorations::remap_byte_for_whitespace_dots(
                row.raw_slice_text,
                raw_local,
                ranges,
            ),
            None => raw_local,
        };
        let label = format_label(&hint.label, hint.kind);
        let trail_gap = hint_has_trailing_gap(hint, &label);
        resolved.push(ResolvedHint {
            anchor_byte: disp_anchor,
            label,
            kind: hint.kind,
            lead_gap: hint_has_leading_gap(hint),
            trail_gap,
        });
    }
    resolved.sort_by_key(|h| h.anchor_byte);
    resolved.truncate(MAX_INLINE_INLAY_HINTS);
    resolved
}

/// Merges base highlights and whitespace-remapped carets into display-text coordinates.
fn combine_row_highlights(row: &InlineInlayRow<'_>) -> Vec<TextHighlight> {
    let mut combined = Vec::with_capacity(row.base_highlights.len() + row.carets.len());
    combined.extend_from_slice(row.base_highlights);
    for c in row.carets {
        let (s, e) = match row.ws_ranges {
            Some(ranges) => (
                super::decorations::remap_byte_for_whitespace_dots(
                    row.raw_slice_text,
                    c.start_byte() as usize,
                    ranges,
                ) as u32,
                super::decorations::remap_byte_for_whitespace_dots(
                    row.raw_slice_text,
                    c.end_byte() as usize,
                    ranges,
                ) as u32,
            ),
            None => (c.start_byte(), c.end_byte()),
        };
        if let Ok(hl) = TextHighlight::new_checked(s, e, c.style(), c.kind()) {
            combined.push(hl);
        }
    }
    combined
}

/// Emits segment 0 at `row_node.child(4)` and remaining interleaved pills/segments under `inlay_root`.
fn emit_segments_to_writer(
    writer: &mut SlotWriter,
    segments: &[InlineSegment<'_>],
    combined: &[TextHighlight],
    row: &InlineInlayRow<'_>,
) {
    if let Some(InlineSegment::Text {
        byte_start,
        byte_end,
        text,
        ..
    }) = segments.first()
    {
        emit_one_text_segment(writer, row.row_node.child(4), segments, 0, *byte_start, *byte_end, text, combined, row);
    }
    let root = inlay_root_key(row.row_node);
    writer.begin_container(root, row.hl_styles.inlay_hint_row);
    for (idx, seg) in segments.iter().enumerate().skip(1) {
        match seg {
            InlineSegment::Text { seg_ordinal, byte_start, byte_end, text } => {
                let node = inlay_seg_node_key(row.row_node, *seg_ordinal);
                emit_one_text_segment(writer, node, segments, idx, *byte_start, *byte_end, text, combined, row);
            }
            InlineSegment::Hint { hint_index, label, lead_gap, trail_gap, .. } => {
                if *lead_gap {
                    writer.begin_container(root.child(INLAY_LEAD_GAP_BASE + *hint_index as u64), row.hl_styles.inlay_hint_gap);
                    writer.end();
                }
                let pill_node = inlay_hint_node_key(row.row_node, *hint_index);
                writer.begin_container(pill_node, row.hl_styles.inlay_hint_pill);
                writer.text_styled(pill_node.child(1), row.hl_styles.inlay_hint_text, label);
                writer.end();
                if *trail_gap {
                    writer.begin_container(root.child(INLAY_TRAIL_GAP_BASE + *hint_index as u64), row.hl_styles.inlay_hint_gap);
                    writer.end();
                }
            }
        }
    }
    writer.end();
}

#[allow(
    clippy::too_many_arguments,
    reason = "Direct slice projection avoids per-segment wrapper allocation"
)]
fn emit_one_text_segment(
    writer: &mut SlotWriter,
    node: NodeKey,
    segments: &[InlineSegment<'_>],
    seg_idx: usize,
    byte_start: usize,
    byte_end: usize,
    text: &str,
    highlights: &[TextHighlight],
    row: &InlineInlayRow<'_>,
) {
    let seg_spans = remap_spans(row.display_spans, byte_start, byte_end);
    let seg_hl = clip_highlights_to_segment(highlights, segments, seg_idx, byte_start, byte_end);
    let seg_sel = clip_selection_to_segment(row.selection_ranges, byte_start, byte_end);
    if text.is_empty() {
        writer.text_static(node, row.syntax.body, "");
        if !seg_hl.is_empty() {
            writer.text_highlights(&seg_hl);
        }
        return;
    }
    emit_styled_text_with_selection(writer, node, text, &seg_spans, row.syntax, &seg_hl, &seg_sel);
}

/// Clips and shifts highlights into one inline segment while honoring canonical caret ownership.
fn clip_highlights_to_segment(
    highlights: &[TextHighlight],
    segments: &[InlineSegment<'_>],
    seg_idx: usize,
    byte_start: usize,
    byte_end: usize,
) -> Vec<TextHighlight> {
    let mut out = Vec::new();
    for &hl in highlights {
        if hl.kind() == TextHighlightKind::Caret {
            let (owner_ord, local) = segment_for_source_byte(segments, hl.start_byte() as usize);
            if let Some(InlineSegment::Text { seg_ordinal, .. }) = segments.get(seg_idx)
                && *seg_ordinal == owner_ord
            {
                out.push(TextHighlight::caret(local as u32, hl.style()));
            }
            continue;
        }
        let s = hl.start_byte() as usize;
        let e = hl.end_byte() as usize;
        if e <= byte_start || s >= byte_end {
            continue;
        }
        let cs = s.max(byte_start) - byte_start;
        let ce = e.min(byte_end) - byte_start;
        if cs < ce
            && let Ok(clipped) =
                TextHighlight::new_checked(cs as u32, ce as u32, hl.style(), hl.kind())
        {
            out.push(clipped);
        }
    }
    out
}

/// Clips selection byte ranges into `[byte_start, byte_end)` segment coordinates.
fn clip_selection_to_segment(
    sel_ranges: &[(usize, usize)],
    byte_start: usize,
    byte_end: usize,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for &(s, e) in sel_ranges {
        if e <= byte_start || s >= byte_end {
            continue;
        }
        let cs = s.max(byte_start) - byte_start;
        let ce = e.min(byte_end) - byte_start;
        if cs < ce {
            out.push((cs, ce));
        }
    }
    out
}

#[cfg(test)]
#[path = "inlay_hints/tests.rs"]
mod tests;
