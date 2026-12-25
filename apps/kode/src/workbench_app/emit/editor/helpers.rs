// @author kongweiguang

//! Caret splitting, word wrapping, minimap, and scrollbar helpers for editor emission.

use kpui::prelude::{NodeKey, SlotWriter, TextHighlight, TextPaintSpan, validate_text_paint_spans};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::super::common::RenderContext;
use crate::workbench_app::chrome::text::SyntaxStyles;
use crate::workbench_app::model::{EditorLineView, SyntaxSpanView};
use crate::workbench_app::shell_state::ListViewport;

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
pub(crate) fn emit_styled_text_with_highlights(
    writer: &mut SlotWriter,
    node: NodeKey,
    text: &str,
    source_spans: &[SyntaxSpanView],
    syntax: &SyntaxStyles,
    highlights: &[TextHighlight],
) {
    if text.is_empty() {
        return;
    }
    if let Some(spans) = paint_spans(text, source_spans, syntax) {
        writer.text_spans(node, text, &spans, syntax.body);
    } else {
        writer.text_styled(node, syntax.body, text);
    }
    if !highlights.is_empty() {
        writer.text_highlights(highlights);
    }
}

/// Emits a crisp bounded minimap strip (at most `MAX_MINIMAP_ROWS` bars) along the right edge.
pub(crate) fn emit_minimap(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let lines = &context.view.editor_lines;
    if lines.is_empty() {
        return;
    }
    let sample_count = lines.len().min(MAX_MINIMAP_ROWS);
    let step = lines.len().max(1) as f32 / sample_count.max(1) as f32;
    writer.begin_container(node, context.styles.shell.editor.minimap_rail);
    for row_idx in 0..sample_count {
        let src_idx = ((row_idx as f32 * step).floor() as usize).min(lines.len() - 1);
        let bar_style = if lines[src_idx].number == context.view.cursor_line {
            context.styles.shell.editor.tab_accent
        } else {
            context.styles.shell.editor.minimap_bar
        };
        writer.begin_container(node.child(row_idx as u64 + 1), bar_style);
        writer.end();
    }
    writer.end();
}

/// Emits a slim vertical scrollbar when `total_lines > visible_lines` using `ListViewport`.
pub(crate) fn emit_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    first_line: usize,
    visible_lines: usize,
    total_lines: usize,
) {
    let vp = ListViewport::new(first_line, visible_lines, 0, total_lines);
    let track_px = (visible_lines.max(1) as f32 * 22.0).max(24.0);
    if vp.scrollbar_thumb(track_px).is_none() {
        return;
    }
    writer.begin_container(node, context.styles.shell.editor.scrollbar_track);
    writer.begin_container(node.child(1), context.styles.shell.editor.scrollbar_thumb);
    writer.end();
    writer.end();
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
fn paint_spans(
    text: &str,
    source_spans: &[SyntaxSpanView],
    styles: &SyntaxStyles,
) -> Option<Vec<TextPaintSpan>> {
    let spans: Vec<TextPaintSpan> = source_spans
        .iter()
        .map(|span| TextPaintSpan::new(span.start_byte, span.end_byte, styles.get(span.kind)))
        .collect();
    let boundaries = compute_grapheme_boundaries(text);
    validate_text_paint_spans(text, &spans, &boundaries)
        .ok()
        .map(|()| spans)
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

/// Computes visible monospace columns for a given width and effective side-dock flags.
pub(crate) fn editor_columns_for(
    viewport_width: f32,
    docks: crate::workbench_app::shell_state::SideDockVisibility,
) -> usize {
    let left_dock = if docks.left { 270.0 } else { 0.0 };
    let right_dock = if docks.right { 286.0 } else { 0.0 };
    let stripes = 76.0;
    let gutter_and_padding = 56.0 + 22.0 + 18.0;
    let available =
        (viewport_width - stripes - left_dock - right_dock - gutter_and_padding).max(120.0);
    (available / 8.4).floor().max(16.0) as usize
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
mod tests {
    use super::*;
    use crate::workbench_app::model::SyntaxKind;
    use kpui::prelude::StyleId;

    fn dummy_styles() -> SyntaxStyles {
        let s = StyleId(1);
        SyntaxStyles {
            body: s,
            comment: StyleId(2),
            keyword: StyleId(3),
            type_: StyleId(4),
            function: StyleId(5),
            string: StyleId(6),
            number: StyleId(7),
            attribute: StyleId(8),
            tag: StyleId(9),
            markdown_code: StyleId(10),
        }
    }

    #[test]
    fn caret_split_preserves_syntax_spans_across_straddling_token() {
        let text = "let 中文 = \"hi\";";
        let kw_end = "let".len() as u32;
        let str_start = text.find("\"hi\"").unwrap_or(0) as u32;
        let str_end = str_start + "\"hi\"".len() as u32;
        let spans = vec![
            SyntaxSpanView {
                start_byte: 0,
                end_byte: kw_end,
                kind: SyntaxKind::Keyword,
            },
            SyntaxSpanView {
                start_byte: str_start,
                end_byte: str_end,
                kind: SyntaxKind::String,
            },
        ];
        // Split right inside the keyword "let" after "l".
        let split = caret_split_window(text, &spans, 1);
        assert_eq!(split.prefix, "l");
        assert_eq!(split.suffix, "et 中文 = \"hi\";");
        assert_eq!(
            split.prefix_spans,
            vec![SyntaxSpanView {
                start_byte: 0,
                end_byte: 1,
                kind: SyntaxKind::Keyword
            }]
        );
        assert_eq!(split.suffix_spans.len(), 2);
        assert_eq!(split.suffix_spans[0].start_byte, 0);
        assert_eq!(split.suffix_spans[0].end_byte, 2);
        assert_eq!(split.suffix_spans[0].kind, SyntaxKind::Keyword);
        assert_eq!(split.suffix_spans[1].kind, SyntaxKind::String);

        let styles = dummy_styles();
        assert!(paint_spans(split.prefix, &split.prefix_spans, &styles).is_some());
        assert!(paint_spans(split.suffix, &split.suffix_spans, &styles).is_some());
    }

    #[test]
    fn caret_split_snaps_mid_cjk_and_emoji_to_grapheme_boundary() {
        let text = "a👨‍👩‍👧‍👦中b";
        let mid_emoji = 3; // inside multi-scalar ZWJ emoji
        let split = caret_split_window(text, &[], mid_emoji);
        assert_eq!(split.prefix, "a");
        assert_eq!(split.suffix, "👨‍👩‍👧‍👦中b");

        let end = caret_split_window(text, &[], text.len() + 10);
        assert_eq!(end.prefix, text);
        assert_eq!(end.suffix, "");

        let empty = caret_split_window("", &[], 0);
        assert_eq!(empty.prefix, "");
        assert_eq!(empty.suffix, "");
    }

    #[test]
    fn wrap_line_window_wraps_long_unicode_lines_and_remaps_spans() {
        let text = "fn 你好世界() {}";
        let fn_end = "fn".len() as u32;
        let spans = vec![SyntaxSpanView {
            start_byte: 0,
            end_byte: fn_end,
            kind: SyntaxKind::Keyword,
        }];
        let wrapped = wrap_line_window(text, &spans, 4);
        assert!(wrapped.len() >= 3);
        let joined: String = wrapped.iter().map(|(s, _)| *s).collect();
        assert_eq!(joined, text);
        assert_eq!(wrapped[0].0, "fn 你");
        assert_eq!(
            wrapped[0].1,
            vec![SyntaxSpanView {
                start_byte: 0,
                end_byte: 2,
                kind: SyntaxKind::Keyword
            }]
        );
        let styles = dummy_styles();
        for (seg, seg_spans) in &wrapped {
            assert!(paint_spans(seg, seg_spans, &styles).is_some());
        }
        assert_eq!(wrap_line_window("", &[], 8), vec![("", Vec::new())]);
    }
}
