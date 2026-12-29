// @author kongweiguang
#![deny(unsafe_code)]

//! Pure inlay-hint column conversion, visual segment splitting, caret X, and mouse hit-test math.
//!
//! Separated from `inlay_hints.rs` so both modules stay compact and easy to audit.

use kode_editor::selection_gesture::{RowMetrics, RowXLayout};
use kode_lsp::{InlayHintItem, InlayHintKind};

/// Maximum inlay hints rendered inline per visual row so frame emission stays bounded.
pub(crate) const MAX_INLINE_INLAY_HINTS: usize = 12;
/// Horizontal padding inside one inlay hint pill on each side in logical pixels.
pub(crate) const INLAY_PILL_PAD_X_PX: f64 = 2.0;
/// Border thickness on each horizontal side of an inlay hint pill in logical pixels.
pub(crate) const INLAY_PILL_BORDER_X_PX: f64 = 1.0;
/// Spacer width emitted when an LSP hint requests `paddingLeft` or `paddingRight`.
pub(crate) const INLAY_GAP_PX: f64 = 2.0;
/// Relative font scale used by `EditorHighlightStyles::inlay_hint_text` vs code body text.
const INLAY_FONT_SCALE: f64 = 12.0 / 13.0;

/// One element in the alternating visual sequence emitted for a row with inline inlay hints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InlineSegment<'a> {
    /// Source code slice spanning `[byte_start, byte_end)` within the owning display text.
    Text {
        seg_ordinal: usize,
        byte_start: usize,
        byte_end: usize,
        text: &'a str,
    },
    /// Non-editable inline LSP hint pill anchored at `anchor_byte`.
    Hint {
        hint_index: usize,
        anchor_byte: usize,
        label: String,
        kind: InlayHintKind,
        lead_gap: bool,
        trail_gap: bool,
    },
}

/// Resolved byte offset and spacing flags for one visible inline hint inside a line slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ResolvedHint {
    pub(super) anchor_byte: usize,
    pub(super) label: String,
    pub(super) kind: InlayHintKind,
    pub(super) lead_gap: bool,
    pub(super) trail_gap: bool,
}

/// Converts a 1-based LSP UTF-16 column offset into a clamped UTF-8 char boundary byte offset.
///
/// Handles ASCII, multi-byte CJK code points, surrogate pairs, and stale out-of-bounds hints
/// without panicking or slicing mid-codepoint.
#[must_use]
pub(crate) fn utf16_col_to_byte_offset(line_text: &str, col_1based: u64) -> usize {
    let target_u16 = usize::try_from(col_1based.saturating_sub(1)).unwrap_or(usize::MAX);
    if target_u16 == 0 || line_text.is_empty() {
        return 0;
    }
    let mut u16_acc = 0_usize;
    for (byte_idx, ch) in line_text.char_indices() {
        if u16_acc >= target_u16 {
            return byte_idx;
        }
        let next_u16 = u16_acc.saturating_add(ch.len_utf16());
        if target_u16 < next_u16 {
            return byte_idx;
        }
        u16_acc = next_u16;
    }
    line_text.len()
}

/// Ensures concise `: i32` spacing on compact type hints while preserving path colons (`::T`).
#[must_use]
pub(crate) fn format_inlay_hint_label(raw: &str, _kind: InlayHintKind) -> String {
    if let Some(rest) = raw.strip_prefix(':')
        && !rest.is_empty()
        && !rest.starts_with(':')
        && !rest.starts_with(char::is_whitespace)
    {
        let mut out = String::with_capacity(raw.len() + 1);
        out.push_str(": ");
        out.push_str(rest);
        return out;
    }
    raw.to_owned()
}

/// Returns whether a hint requests a leading visual spacer before its pill.
#[inline]
#[must_use]
pub(super) const fn hint_has_leading_gap(hint: &InlayHintItem) -> bool {
    hint.padding_left
}

/// Returns whether a hint needs a trailing visual spacer after its pill.
#[inline]
#[must_use]
pub(super) fn hint_has_trailing_gap(hint: &InlayHintItem, formatted_label: &str) -> bool {
    hint.padding_right
        || (hint.kind == InlayHintKind::Parameter
            && !formatted_label.ends_with(char::is_whitespace))
}

/// Horizontal spacer flags accompanying one inline inlay hint pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HintPadding {
    pub(crate) lead: bool,
    pub(crate) trail: bool,
}

/// Computes the total horizontal pixel width occupied by one hint pill including gaps.
#[must_use]
pub(crate) fn hint_total_width_px(
    label: &str,
    padding: HintPadding,
    metrics: RowMetrics,
) -> f64 {
    let hint_metrics = RowMetrics {
        cell_width_px: metrics.cell_width_px * INLAY_FONT_SCALE,
        ..metrics
    };
    let text_w = RowXLayout::build(label, hint_metrics)
        .position_at_byte(label.len())
        .1;
    let mut total = text_w + (INLAY_PILL_PAD_X_PX + INLAY_PILL_BORDER_X_PX) * 2.0;
    if padding.lead {
        total += INLAY_GAP_PX;
    }
    if padding.trail {
        total += INLAY_GAP_PX;
    }
    total
}

/// Splits `text` into alternating source-code and inline inlay-hint segments in visual order.
///
/// Hints are sorted stably by resolved UTF-8 byte offset so stale or unsorted server batches
/// never scramble visual runs or panic on multi-byte boundaries.
#[must_use]
#[cfg(test)]
pub(crate) fn split_line_with_inlay_hints<'a>(
    text: &'a str,
    hints: &[&'a InlayHintItem],
    max_hints: usize,
) -> Vec<InlineSegment<'a>> {
    split_slice_with_inlay_hints(text, text, 0, hints, max_hints)
}

/// Splits a scrolled or wrapped line slice against hints anchored in `full_line_text`.
#[must_use]
pub(crate) fn split_slice_with_inlay_hints<'a>(
    full_line_text: &str,
    slice_text: &'a str,
    slice_byte_start: usize,
    hints: &[&'a InlayHintItem],
    max_hints: usize,
) -> Vec<InlineSegment<'a>> {
    if hints.is_empty() || max_hints == 0 {
        return Vec::new();
    }
    let slice_byte_end = slice_byte_start.saturating_add(slice_text.len());
    let mut resolved = Vec::with_capacity(hints.len().min(max_hints));
    for hint in hints {
        if hint.label.is_empty() {
            continue;
        }
        let full_anchor = utf16_col_to_byte_offset(full_line_text, hint.col);
        if full_anchor < slice_byte_start || full_anchor > slice_byte_end {
            continue;
        }
        let local_anchor = snap_char_boundary(slice_text, full_anchor - slice_byte_start);
        let label = format_inlay_hint_label(&hint.label, hint.kind);
        let trail_gap = hint_has_trailing_gap(hint, &label);
        resolved.push(ResolvedHint {
            anchor_byte: local_anchor,
            label,
            kind: hint.kind,
            lead_gap: hint_has_leading_gap(hint),
            trail_gap,
        });
    }
    if resolved.is_empty() {
        return Vec::new();
    }
    resolved.sort_by_key(|h| h.anchor_byte);
    resolved.truncate(max_hints);
    build_segments_from_resolved(slice_text, resolved)
}

/// Builds alternating segments from already-remapped display-text anchor offsets.
pub(super) fn build_segments_from_resolved(
    display_text: &str,
    resolved: Vec<ResolvedHint>,
) -> Vec<InlineSegment<'_>> {
    let mut out = Vec::with_capacity(resolved.len() * 2 + 1);
    let mut cursor = 0_usize;
    let mut seg_ordinal = 0_usize;
    for (hint_index, hint) in resolved.into_iter().enumerate() {
        let anchor = snap_char_boundary(display_text, hint.anchor_byte).max(cursor);
        out.push(InlineSegment::Text {
            seg_ordinal,
            byte_start: cursor,
            byte_end: anchor,
            text: &display_text[cursor..anchor],
        });
        seg_ordinal += 1;
        out.push(InlineSegment::Hint {
            hint_index,
            anchor_byte: anchor,
            label: hint.label,
            kind: hint.kind,
            lead_gap: hint.lead_gap,
            trail_gap: hint.trail_gap,
        });
        cursor = anchor;
    }
    out.push(InlineSegment::Text {
        seg_ordinal,
        byte_start: cursor,
        byte_end: display_text.len(),
        text: &display_text[cursor..],
    });
    out
}

/// Resolves the canonical `(seg_ordinal, local_byte)` owning a caret at `byte_offset`.
///
/// Parameter hints place boundary carets at the start of the following argument segment
/// (`values: |&data`), whereas type and other hints keep boundary carets at the end of the
/// preceding identifier segment (`let total|: i32`).
#[must_use]
pub(crate) fn segment_for_source_byte(
    segments: &[InlineSegment<'_>],
    byte_offset: usize,
) -> (usize, usize) {
    let mut last_text = (0_usize, 0_usize);
    for (idx, seg) in segments.iter().enumerate() {
        let InlineSegment::Text {
            seg_ordinal,
            byte_start,
            byte_end,
            ..
        } = *seg
        else {
            continue;
        };
        last_text = (seg_ordinal, byte_end.saturating_sub(byte_start));
        if byte_offset < byte_start {
            return (seg_ordinal, 0);
        }
        if byte_offset < byte_end {
            return (seg_ordinal, byte_offset - byte_start);
        }
        if byte_offset == byte_end {
            let next_is_param = matches!(
                segments.get(idx + 1),
                Some(InlineSegment::Hint {
                    kind: InlayHintKind::Parameter,
                    ..
                })
            );
            if next_is_param && idx + 2 < segments.len() {
                continue;
            }
            return (seg_ordinal, byte_end - byte_start);
        }
    }
    last_text
}

/// Maps a source byte offset on `line_text` to its visual X coordinate including inline hints.
///
/// Delegates straight to `RowXLayout` when `hints` is empty so non-hinted lines stay zero-cost.
#[cfg(test)]
#[must_use]
pub(crate) fn source_byte_to_visual_x(
    line_text: &str,
    byte_offset: usize,
    hints: &[&InlayHintItem],
    metrics: RowMetrics,
) -> f64 {
    if hints.is_empty() {
        return RowXLayout::build(line_text, metrics)
            .position_at_byte(byte_offset.min(line_text.len()))
            .1;
    }
    let segments = split_line_with_inlay_hints(line_text, hints, MAX_INLINE_INLAY_HINTS);
    if segments.is_empty() {
        return RowXLayout::build(line_text, metrics)
            .position_at_byte(byte_offset.min(line_text.len()))
            .1;
    }
    let clamped = byte_offset.min(line_text.len());
    let (target_seg, local_byte) = segment_for_source_byte(&segments, clamped);
    let mut x_cursor = 0.0_f64;
    for seg in &segments {
        match seg {
            InlineSegment::Text {
                seg_ordinal, text, ..
            } => {
                let layout = RowXLayout::build(text, metrics);
                if *seg_ordinal == target_seg {
                    return x_cursor + layout.position_at_byte(local_byte.min(text.len())).1;
                }
                x_cursor += layout.position_at_byte(text.len()).1;
            }
            InlineSegment::Hint {
                label,
                lead_gap,
                trail_gap,
                ..
            } => {
                x_cursor += hint_total_width_px(
                    label,
                    HintPadding {
                        lead: *lead_gap,
                        trail: *trail_gap,
                    },
                    metrics,
                );
            }
        }
    }
    x_cursor
}

/// Maps a visual X coordinate relative to the line's text origin back to a safe source byte offset.
///
/// Delegates straight to `RowXLayout` when `hints` is empty; clicks inside a hint pill snap
/// cleanly to the hint's source anchor byte.
#[must_use]
pub(crate) fn visual_x_to_source_byte(
    line_text: &str,
    rel_x_px: f64,
    hints: &[&InlayHintItem],
    metrics: RowMetrics,
) -> usize {
    if hints.is_empty() {
        return RowXLayout::build(line_text, metrics).byte_at_x(0, rel_x_px.max(0.0));
    }
    let segments = split_slice_with_inlay_hints(line_text, line_text, 0, hints, MAX_INLINE_INLAY_HINTS);
    if segments.is_empty() {
        return RowXLayout::build(line_text, metrics).byte_at_x(0, rel_x_px.max(0.0));
    }
    if !rel_x_px.is_finite() || rel_x_px <= 0.0 {
        return 0;
    }
    let mut x_cursor = 0.0_f64;
    for seg in &segments {
        match seg {
            InlineSegment::Text {
                byte_start, text, ..
            } => {
                let layout = RowXLayout::build(text, metrics);
                let seg_w = layout.position_at_byte(text.len()).1;
                if rel_x_px <= x_cursor + seg_w {
                    return byte_start.saturating_add(layout.byte_at_x(0, rel_x_px - x_cursor));
                }
                x_cursor += seg_w;
            }
            InlineSegment::Hint {
                anchor_byte,
                label,
                lead_gap,
                trail_gap,
                ..
            } => {
                let hint_w = hint_total_width_px(
                    label,
                    HintPadding {
                        lead: *lead_gap,
                        trail: *trail_gap,
                    },
                    metrics,
                );
                if rel_x_px < x_cursor + hint_w {
                    return *anchor_byte;
                }
                x_cursor += hint_w;
            }
        }
    }
    line_text.len()
}

/// Clamps `byte_offset` down to a valid UTF-8 scalar boundary inside `text`.
pub(super) fn snap_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut b = byte_offset.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    b
}
