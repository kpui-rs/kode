// @author kongweiguang
//! Caret splitting, word wrapping, minimap, and scrollbar helpers for editor emission.
use super::super::common::RenderContext;
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::model::{EditorLineView, SyntaxKind, SyntaxSpanView};
use kpui::prelude::{NodeKey, SlotWriter, TextHighlight, TextPaintSpan, validate_text_paint_spans};
use kpui::types::text_span::compute_grapheme_boundaries;
/// Hard upper bound on emitted minimap indicator rows per frame.
pub(crate) const MAX_MINIMAP_ROWS: usize = 64;
/// Result of splitting a visible line slice at a grapheme-safe caret boundary.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CaretSplit<'a> {
    pub(crate) prefix: &'a str,
    pub(crate) prefix_spans: Vec<SyntaxSpanView>,
    pub(crate) suffix: &'a str,
    pub(crate) suffix_spans: Vec<SyntaxSpanView>,
}
/// One wrapped visual segment of a logical line along with its byte bounds in the source slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WrappedSegment<'a> {
    pub(crate) text: &'a str,
    pub(crate) spans: Vec<SyntaxSpanView>,
    pub(crate) byte_start: usize,
    pub(crate) byte_end: usize,
}
/// Splits `text` at `cursor_byte` (snapped to a grapheme boundary) while preserving syntax spans.
#[cfg(test)]
pub(crate) fn caret_split_window<'a>(
    text: &'a str,
    spans: &[SyntaxSpanView],
    cursor_byte: usize,
) -> CaretSplit<'a> {
    let bounds = compute_grapheme_boundaries(text);
    let split_byte = snap_to_boundary(&bounds, cursor_byte.min(text.len()));
    let prefix = &text[..split_byte];
    let suffix = &text[split_byte..];
    CaretSplit {
        prefix,
        prefix_spans: remap_spans(spans, 0, split_byte),
        suffix,
        suffix_spans: remap_spans(spans, split_byte, text.len()),
    }
}
/// Wraps one line into visual slices of at most `max_cols` grapheme clusters.
#[cfg(test)]
pub(crate) fn wrap_line_window<'a>(
    text: &'a str,
    spans: &[SyntaxSpanView],
    max_cols: usize,
) -> Vec<(&'a str, Vec<SyntaxSpanView>)> {
    wrap_line_window_with_bounds(text, spans, max_cols)
        .into_iter()
        .map(|segment| (segment.text, segment.spans))
        .collect()
}
/// Wraps one line into grapheme-safe segments while retaining source-relative byte bounds.
pub(crate) fn wrap_line_window_with_bounds<'a>(
    text: &'a str,
    spans: &[SyntaxSpanView],
    max_cols: usize,
) -> Vec<WrappedSegment<'a>> {
    if text.is_empty() {
        return vec![WrappedSegment {
            text: "",
            spans: Vec::new(),
            byte_start: 0,
            byte_end: 0,
        }];
    }
    let cols = max_cols.max(1);
    let bounds = compute_grapheme_boundaries(text);
    let cluster_count = bounds.len().saturating_sub(1);
    if cluster_count <= cols {
        return vec![WrappedSegment {
            text,
            spans: remap_spans(spans, 0, text.len()),
            byte_start: 0,
            byte_end: text.len(),
        }];
    }
    let mut segments = Vec::with_capacity(cluster_count.div_ceil(cols));
    let mut start_cluster = 0_usize;
    while start_cluster < cluster_count {
        let end_cluster = start_cluster.saturating_add(cols).min(cluster_count);
        let byte_start = bounds[start_cluster];
        let byte_end = bounds[end_cluster];
        segments.push(WrappedSegment {
            text: &text[byte_start..byte_end],
            spans: remap_spans(spans, byte_start, byte_end),
            byte_start,
            byte_end,
        });
        start_cluster = end_cluster;
    }
    segments
}
/// Slices `[start_col, start_col + max_cols)` on grapheme boundaries, returning byte bounds.
pub(crate) fn clip_line_window_with_bounds<'a>(
    text: &'a str,
    spans: &[SyntaxSpanView],
    start_col: usize,
    max_cols: usize,
) -> (&'a str, Vec<SyntaxSpanView>, usize, usize) {
    if start_col == 0 && text.chars().count() <= max_cols {
        return (text, spans.to_vec(), 0, text.len());
    }
    let boundaries = compute_grapheme_boundaries(text);
    let cluster_count = boundaries.len().saturating_sub(1);
    let first = start_col.min(cluster_count);
    let last = first.saturating_add(max_cols).min(cluster_count);
    let byte_start = boundaries[first];
    let byte_end = boundaries[last];
    let clipped = &text[byte_start..byte_end];
    let remapped = remap_spans(spans, byte_start, byte_end);
    (clipped, remapped, byte_start, byte_end)
}
/// Emits one text run with validated syntax spans, falling back to plain styled text on mismatch.
#[allow(
    dead_code,
    reason = "Retained as direct non-highlighted helper alongside emit_styled_text_with_highlights"
)]
pub(crate) fn emit_styled_text(
    writer: &mut SlotWriter,
    node: NodeKey,
    text: &str,
    source_spans: &[SyntaxSpanView],
    syntax: &SyntaxStyles,
) {
    emit_styled_text_with_highlights(writer, node, text, source_spans, syntax, &[]);
}
/// Emits one text run with syntax foreground spans and optional non-layout `TextHighlight` overlays.
#[allow(
    dead_code,
    reason = "Retained for callers without selection-aware comment contrast"
)]
pub(crate) fn emit_styled_text_with_highlights(
    writer: &mut SlotWriter,
    node: NodeKey,
    text: &str,
    source_spans: &[SyntaxSpanView],
    syntax: &SyntaxStyles,
    highlights: &[TextHighlight],
) {
    emit_styled_text_with_selection(writer, node, text, source_spans, syntax, highlights, &[]);
}
/// Emits syntax spans while lifting comment contrast inside active selection byte ranges.
pub(crate) fn emit_styled_text_with_selection(
    writer: &mut SlotWriter,
    node: NodeKey,
    text: &str,
    source_spans: &[SyntaxSpanView],
    syntax: &SyntaxStyles,
    highlights: &[TextHighlight],
    selection_ranges: &[(usize, usize)],
) {
    if text.is_empty() {
        return;
    }
    if let Some(spans) = paint_spans_with_selection(text, source_spans, syntax, selection_ranges) {
        writer.text_spans(node, text, &spans, syntax.body);
    } else {
        writer.text_styled(node, syntax.body, text);
    }
    if !highlights.is_empty() {
        writer.text_highlights(highlights);
    }
}
/// Computes the live editor surface width from viewport and active docks (using v5 metrics).
pub(super) fn compute_editor_surface_width(context: &RenderContext<'_>) -> f32 {
    use crate::theme::metrics::{LEFT_DOCK, PANEL_GAP, RIGHT_DOCK, STRIPE_W};
    let vw = context.viewport.width.0;
    let docks = crate::workbench_app::shell_state::effective_side_docks(
        vw,
        crate::workbench_app::shell_state::SideDockVisibility {
            left: context.left_visible,
            right: context.right_visible,
        },
    );
    let (left_w, right_w) = match context.w10 {
        Some(w10) => (
            if docks.left {
                w10.layout_prefs.effective_left_width(vw, docks)
            } else {
                0.0
            },
            if docks.right {
                w10.layout_prefs.effective_right_width(vw, docks)
            } else {
                0.0
            },
        ),
        None => (
            if docks.left { LEFT_DOCK } else { 0.0 },
            if docks.right { RIGHT_DOCK } else { 0.0 },
        ),
    };
    let mut surface_w = vw - (STRIPE_W * 2.0) - (PANEL_GAP * 2.0) - 2.0;
    if docks.left {
        surface_w -= left_w + PANEL_GAP;
    }
    if docks.right {
        surface_w -= right_w + PANEL_GAP;
    }
    surface_w.max(0.0)
}
/// Emits clickable document-wide minimap bands (`84px` wide; auto-hidden below `480px` editor width).
pub(crate) fn emit_minimap(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let surface_w = compute_editor_surface_width(context);
    if !kode_editor::minimap::should_show_minimap(surface_w) {
        return;
    }
    let total_lines = context.view.editor_total_lines;
    let lines = &context.view.editor_lines;
    if total_lines == 0 && lines.is_empty() {
        return;
    }
    let effective_total = total_lines.max(lines.last().map_or(0, |l| l.number));
    let first_visible = lines.first().map_or(1, |l| l.number);
    let last_visible = lines.last().map_or(first_visible, |l| l.number);
    let snapshot = kode_editor::MinimapSnapshot::build(effective_total, MAX_MINIMAP_ROWS, |idx| {
        let line_no = idx.saturating_add(1);
        if line_no >= first_visible && line_no <= last_visible {
            let offset = line_no.saturating_sub(first_visible) as usize;
            if let Some(line) = lines.get(offset) {
                let non_ws = line
                    .text
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .count()
                    .min(80);
                let density = ((non_ws * 255) / 80).min(255) as u8;
                return (kode_editor::MiniColor::Code, density);
            }
        }
        // Keep stable low-cost baseline density across off-viewport document regions.
        (kode_editor::MiniColor::Plain, 64)
    });
    let bands = super::folding_minimap::snapshot_to_bands(&snapshot);
    super::folding_minimap::emit_minimap_bands(
        writer,
        node,
        &context.styles.minimap_bands,
        &bands,
        context.routes.w10.minimap_jump_line,
    );
}
/// Emits a proportional overlay scrollbar using `f64` `kode_editor::scroll_anchor` math when
/// content overflows so million-line files preserve smooth, exact thumb positioning.
pub(crate) fn emit_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    first_line: usize,
    visible_lines: usize,
    total_lines: usize,
) {
    let row_h = f64::from(context.editor_font_tier.row_height_px.max(12.0));
    let track_h_f64 = (visible_lines.max(1) as f64 * row_h).max(24.0);
    let max_scroll_px = (total_lines.saturating_sub(visible_lines.max(1)) as f64) * row_h;
    let current_scroll_px = ((first_line as f64) * row_h
        + context.shell.w6.editor_scroll_sub_line_px.max(0.0))
    .clamp(0.0, max_scroll_px);
    let Some(thumb_f64) = kode_editor::scroll_anchor::compute_scrollbar_thumb(
        current_scroll_px,
        (total_lines as f64) * row_h,
        (visible_lines.max(1) as f64) * row_h,
        max_scroll_px,
        track_h_f64,
        kode_editor::scroll_anchor::ScrollbarConfig::default(),
    ) else {
        return;
    };
    let thumb = super::super::scrollbar::ScrollbarThumb {
        top_px: thumb_f64.thumb_offset_px as f32,
        height_px: thumb_f64.thumb_len_px as f32,
        max_offset: total_lines.saturating_sub(visible_lines.max(1)),
        max_travel_px: thumb_f64.scrollable_track_px as f32,
    };
    let mut surface_w = compute_editor_surface_width(context);
    if context.shell.settings.minimap && kode_editor::minimap::should_show_minimap(surface_w) {
        surface_w -= kode_editor::minimap::MINIMAP_WIDTH_PX;
    }
    let track_x = (surface_w - super::super::scrollbar::SCROLLBAR_TRACK_WIDTH_PX - 2.0).max(0.0);
    let ticks = if context.shell.w6.find_replace.open {
        super::decorations::find_tick_offsets_px(
            &context.shell.w6.find_replace.match_lines,
            total_lines,
            track_h_f64 as f32,
            64,
        )
    } else {
        Vec::new()
    };
    let markers = super::overview_markers::collect(context, total_lines, track_h_f64 as f32);
    super::super::scrollbar::emit_overlay_scrollbar_with_markers(
        writer,
        &context.styles.scrollbar,
        node,
        thumb,
        track_x,
        track_h_f64 as f32,
        &ticks,
        &markers,
    );
}
/// Clips and shifts syntax spans into local coordinates `[byte_start, byte_end)`.
fn remap_spans(
    spans: &[SyntaxSpanView],
    byte_start: usize,
    byte_end: usize,
) -> Vec<SyntaxSpanView> {
    let start_u32 = u32::try_from(byte_start).unwrap_or(u32::MAX);
    let end_u32 = u32::try_from(byte_end).unwrap_or(u32::MAX);
    spans
        .iter()
        .filter_map(|span| {
            if span.end_byte <= start_u32 || span.start_byte >= end_u32 {
                return None;
            }
            let s = span.start_byte.max(start_u32).saturating_sub(start_u32);
            let e = span.end_byte.min(end_u32).saturating_sub(start_u32);
            (s < e).then_some(SyntaxSpanView {
                start_byte: s,
                end_byte: e,
                kind: span.kind,
            })
        })
        .collect()
}
/// Snaps `byte_offset` down to the nearest valid grapheme cluster boundary.
#[cfg(test)]
fn snap_to_boundary(boundaries: &[usize], byte_offset: usize) -> usize {
    let idx = boundaries.partition_point(|&b| b <= byte_offset);
    if idx == 0 { 0 } else { boundaries[idx - 1] }
}
/// Converts semantic ranges to the 12B ABI and independently validates every cluster edge.
#[cfg(test)]
fn paint_spans(
    text: &str,
    source_spans: &[SyntaxSpanView],
    styles: &SyntaxStyles,
) -> Option<Vec<TextPaintSpan>> {
    paint_spans_with_selection(text, source_spans, styles, &[])
}
/// Splits comment spans overlapping active selections onto `comment_selected` for crisp contrast.
fn paint_spans_with_selection(
    text: &str,
    source_spans: &[SyntaxSpanView],
    styles: &SyntaxStyles,
    selection_ranges: &[(usize, usize)],
) -> Option<Vec<TextPaintSpan>> {
    let mut spans: Vec<TextPaintSpan> = Vec::with_capacity(source_spans.len());
    for span in source_spans {
        if span.kind == SyntaxKind::Comment && !selection_ranges.is_empty() {
            append_split_comment_spans(span, styles, selection_ranges, &mut spans);
        } else {
            // `SyntaxKind::Attribute` marks Markdown link spans in emission; annotations are
            // downgraded to `Body` by the role mapper so they keep calm body ink.
            let style = if span.kind == SyntaxKind::Attribute {
                styles.markdown_link()
            } else {
                styles.get(span.kind)
            };
            spans.push(TextPaintSpan::new(span.start_byte, span.end_byte, style));
        }
    }
    let boundaries = compute_grapheme_boundaries(text);
    validate_text_paint_spans(text, &spans, &boundaries)
        .ok()
        .map(|()| spans)
}
/// Partitions one comment span across selection edges so only selected slices brighten.
fn append_split_comment_spans(
    span: &SyntaxSpanView,
    styles: &SyntaxStyles,
    sel: &[(usize, usize)],
    out: &mut Vec<TextPaintSpan>,
) {
    let (s0, e0) = (span.start_byte as usize, span.end_byte as usize);
    let mut pts = vec![s0, e0];
    for &(rs, re) in sel {
        let (cs, ce) = (rs.clamp(s0, e0), re.clamp(s0, e0));
        if cs < ce {
            pts.extend([cs, ce]);
        }
    }
    pts.sort_unstable();
    pts.dedup();
    for pair in pts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a >= b {
            continue;
        }
        let style = if sel.iter().any(|&(rs, re)| rs <= a && re >= b) {
            styles.comment_selected
        } else {
            styles.comment
        };
        if let (Ok(start), Ok(end)) = (u32::try_from(a), u32::try_from(b)) {
            out.push(TextPaintSpan::new(start, end, style));
        }
    }
}
/// Estimates visible monospace column capacity from the live logical viewport width.
pub(crate) fn visible_editor_columns(context: &RenderContext<'_>) -> usize {
    let minimap_w = if context.shell.settings.minimap {
        56.0
    } else {
        0.0
    };
    editor_columns_for(
        (context.viewport.width.0 - minimap_w).max(160.0),
        crate::workbench_app::shell_state::SideDockVisibility {
            left: context.left_visible,
            right: context.right_visible,
        },
    )
}
/// Estimates visible monospace columns when the editor surface is constrained (e.g. Markdown Split).
pub(crate) fn visible_editor_columns_for_surface_width(surface_width_px: f32) -> usize {
    let gutter_and_padding = super::guides::GUTTER_BASE_WIDTH_PX + 22.0 + 18.0;
    let available = (surface_width_px - gutter_and_padding).max(80.0);
    let cell = crate::workbench_app::font_metrics::TextMetrics::for_font_size(
        crate::theme::metrics::CODE_FONT,
    )
    .cell_width_px();
    (available / cell).floor().max(12.0) as usize
}
/// Computes visible monospace columns for a given width and effective side-dock flags.
pub(crate) fn editor_columns_for(
    viewport_width: f32,
    docks: crate::workbench_app::shell_state::SideDockVisibility,
) -> usize {
    let left_dock = if docks.left {
        crate::theme::metrics::LEFT_DOCK
    } else {
        0.0
    };
    let right_dock = if docks.right {
        crate::theme::metrics::RIGHT_DOCK
    } else {
        0.0
    };
    let stripes = crate::theme::metrics::STRIPE_W * 2.0;
    let gutter_and_padding = super::guides::GUTTER_BASE_WIDTH_PX + 22.0 + 18.0;
    let available =
        (viewport_width - stripes - left_dock - right_dock - gutter_and_padding).max(120.0);
    let cell = crate::workbench_app::font_metrics::TextMetrics::for_font_size(
        crate::theme::metrics::CODE_FONT,
    )
    .cell_width_px();
    (available / cell).floor().max(16.0) as usize
}
/// Computes the horizontal grapheme scroll offset relative to a projected line slice.
pub(crate) fn resolve_line_scroll_col(
    line: &EditorLineView,
    view_scroll_col: usize,
    max_cols: usize,
) -> usize {
    let base = view_scroll_col.saturating_sub(line.slice_start_col);
    if let Some(cursor_byte) = line.cursor_in_slice {
        let bounds = compute_grapheme_boundaries(&line.text);
        let cluster_count = bounds.len().saturating_sub(1);
        if cluster_count == 0 {
            return 0;
        }
        let raw_col = bounds
            .partition_point(|b| *b <= cursor_byte)
            .saturating_sub(1);
        let cursor_col = if cursor_byte >= line.text.len() {
            cluster_count.saturating_sub(1)
        } else {
            raw_col.min(cluster_count.saturating_sub(1))
        };
        let window = max_cols.max(1);
        if cursor_col >= base.saturating_add(window) {
            return cursor_col.saturating_add(1).saturating_sub(window);
        }
        if cursor_col < base {
            return cursor_col;
        }
    }
    base
}
/// Slices a horizontal window `[start_col, start_col + max_cols)` cleanly on grapheme boundaries.
#[cfg(test)]
pub(crate) fn clip_line_window<'a>(
    text: &'a str,
    spans: &[SyntaxSpanView],
    start_col: usize,
    max_cols: usize,
) -> (&'a str, Vec<SyntaxSpanView>) {
    let (clipped, remapped, _, _) = clip_line_window_with_bounds(text, spans, start_col, max_cols);
    (clipped, remapped)
}
#[cfg(test)]
mod tests;
