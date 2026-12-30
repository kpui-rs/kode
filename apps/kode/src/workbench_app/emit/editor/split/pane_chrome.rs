// @author kongweiguang
#![deny(unsafe_code)]

//! Split pane column ruler and proportional overlay scrollbar chrome for `emit/editor/split`.

use kpui::kit::Anchored;
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter};

use super::super::decorations::{
    format_selection_whitespace_dots, remap_byte_for_whitespace_dots, ruler_offsets_px,
};
use super::super::helpers::emit_styled_text_with_selection;
use super::super::row_chrome::{CaretStyleSet, collect_row_caret_highlights_styled};
use super::SplitPaneProps;
use super::pane_rows::PaneRowEmission;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::model::SyntaxSpanView;
use kpui::prelude::TextHighlight;

/// Emits an 80-column vertical ruler strictly clipped inside `pane_width_px`.
pub(super) fn emit_pane_column_ruler(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    surface_node: NodeKey,
    surface_height_px: f32,
    pane_width_px: f32,
    cell_w: f32,
) {
    if !pane.has_document
        || pane.error.is_some()
        || !surface_height_px.is_finite()
        || surface_height_px <= 0.0
    {
        return;
    }
    let origin_x = super::super::guides::gutter_width_px(pane.total_lines, cell_w) + 6.0;
    let scroll_px = pane.scroll_col as f32 * cell_w;
    for (idx, offset) in ruler_offsets_px(&[80], cell_w).into_iter().enumerate() {
        let x = origin_x + offset - scroll_px;
        if x <= origin_x || x >= pane_width_px - 14.0 {
            continue;
        }
        writer.begin_container(
            surface_node.child(95 + idx as u64),
            context.styles.shell.editor.column_ruler,
        );
        let _ = Anchored::apply_box(writer, x, 0.0, 1.0, surface_height_px);
        writer.end();
    }
}

/// Emits a per-pane proportional overlay scrollbar anchored cleanly inside `pane_width_px`.
pub(super) fn emit_pane_scrollbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    scrollbar_node: NodeKey,
    pane: &SplitPaneProps<'_>,
    visible_lines: usize,
    pane_width_px: f32,
) {
    let total_rows = pane.display_rows.max(pane.total_lines).max(1) as usize;
    if total_rows <= visible_lines || visible_lines == 0 {
        return;
    }
    let row_h = f64::from(context.editor_font_tier.row_height_px.max(12.0));
    let track_h_f64 = (visible_lines.max(1) as f64 * row_h).max(24.0);
    let max_scroll_px = (total_rows.saturating_sub(visible_lines.max(1)) as f64) * row_h;
    let first_line = pane.scroll_line as usize;
    let current_scroll_px = ((first_line as f64) * row_h).clamp(0.0, max_scroll_px);
    let Some(thumb_f64) = kode_editor::scroll_anchor::compute_scrollbar_thumb(
        current_scroll_px,
        (total_rows as f64) * row_h,
        (visible_lines.max(1) as f64) * row_h,
        max_scroll_px,
        track_h_f64,
        kode_editor::scroll_anchor::ScrollbarConfig::default(),
    ) else {
        return;
    };
    let thumb = super::super::super::scrollbar::ScrollbarThumb {
        top_px: thumb_f64.thumb_offset_px as f32,
        height_px: thumb_f64.thumb_len_px as f32,
        max_offset: total_rows.saturating_sub(visible_lines.max(1)),
        max_travel_px: thumb_f64.scrollable_track_px as f32,
    };
    let track_x =
        (pane_width_px - super::super::super::scrollbar::SCROLLBAR_TRACK_WIDTH_PX - 2.0).max(0.0);
    super::super::super::scrollbar::emit_overlay_scrollbar_with_markers(
        writer,
        &context.styles.scrollbar,
        scrollbar_node,
        thumb,
        track_x,
        track_h_f64 as f32,
        &[],
        &[],
    );
}

pub(super) fn apply_fixed_width(writer: &mut SlotWriter, width_px: f32) {
    if width_px.is_finite()
        && width_px > 0.0
        && let Ok(ov) =
            LayoutOverride::new_checked(width_px, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(ov);
    }
}

pub(super) fn emit_code_text_run(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &PaneRowEmission<'_>,
) {
    let sel_ranges: Vec<(usize, usize)> = row
        .highlights
        .iter()
        .filter(|h| {
            h.style() == row.hl_styles.selection_bg
                || h.style() == row.hl_styles.selection_inactive_bg
        })
        .map(|h| (h.start_byte() as usize, h.end_byte() as usize))
        .collect();
    let carets = if row.focused_pane {
        collect_row_caret_highlights_styled(
            row.text,
            row.local_cursor,
            row.slice_start_doc,
            &context.shell.w6.editor_extra_carets,
            CaretStyleSet {
                line: context.editor_font_tier.caret,
                block: context.styles.shell.editor.caret_block,
                underline: context.styles.shell.editor.caret_underline,
            },
            context.shell.settings.v5.cursor_style.as_str(),
        )
    } else {
        Vec::new()
    };
    let all_ws = [(0_usize, row.text.len())];
    let ws_ranges: &[(usize, usize)] = match context.shell.settings.v5.render_whitespace.as_str() {
        "all" if !row.text.is_empty() => &all_ws,
        "none" => &[],
        _ => &sel_ranges,
    };
    let has_ws = !ws_ranges.is_empty() && (row.text.contains(' ') || row.text.contains('\t'));
    let syntax = context
        .editor_font_tier
        .syntax
        .with_italic_comments(context.shell.settings.v5.italic_comments);
    let hover_local = row
        .highlights
        .iter()
        .find(|h| {
            h.style() == row.hl_styles.hover_link
                && h.kind() == kpui::prelude::TextHighlightKind::Underline
        })
        .map(|h| (h.start_byte() as usize, h.end_byte() as usize));
    let tinted_spans =
        super::super::helpers::with_hover_link_tint(row.spans, row.text.len(), hover_local);
    let spans = tinted_spans.as_deref().unwrap_or(row.spans);
    if has_ws {
        emit_ws_dotted_run(writer, row, &syntax, &carets, ws_ranges, &sel_ranges);
    } else if row.text.is_empty() {
        writer.text_static(row.node.child(4), syntax.body, "");
        if !carets.is_empty() {
            writer.text_highlights(&carets);
        }
    } else if !carets.is_empty() {
        let mut combined = Vec::with_capacity(row.highlights.len() + carets.len());
        combined.extend_from_slice(row.highlights);
        combined.extend_from_slice(&carets);
        emit_styled_text_with_selection(writer, row.node.child(4), row.text, spans, &syntax, &combined, &sel_ranges);
    } else {
        emit_styled_text_with_selection(writer, row.node.child(4), row.text, spans, &syntax, row.highlights, &sel_ranges);
    }
}

fn emit_ws_dotted_run(
    writer: &mut SlotWriter,
    row: &PaneRowEmission<'_>,
    syntax: &crate::workbench_app::chrome::text::SyntaxStyles,
    carets: &[TextHighlight],
    ws_ranges: &[(usize, usize)],
    sel_ranges: &[(usize, usize)],
) {
    let disp = format_selection_whitespace_dots(row.text, ws_ranges);
    let rm = |b: u32| remap_byte_for_whitespace_dots(row.text, b as usize, ws_ranges) as u32;
    let spans: Vec<SyntaxSpanView> = row
        .spans
        .iter()
        .map(|s| SyntaxSpanView {
            start_byte: rm(s.start_byte),
            end_byte: rm(s.end_byte),
            kind: s.kind,
        })
        .collect();
    let mut hls: Vec<TextHighlight> = row
        .highlights
        .iter()
        .filter_map(|h| {
            TextHighlight::new_checked(rm(h.start_byte()), rm(h.end_byte()), h.style(), h.kind())
                .ok()
        })
        .collect();
    for c in carets {
        if let Ok(hl) =
            TextHighlight::new_checked(rm(c.start_byte()), rm(c.end_byte()), c.style(), c.kind())
        {
            hls.push(hl);
        }
    }
    let sel: Vec<(usize, usize)> = sel_ranges
        .iter()
        .map(|&(s, e)| (rm(s as u32) as usize, rm(e as u32) as usize))
        .collect();
    emit_styled_text_with_selection(writer, row.node.child(4), &disp, &spans, syntax, &hls, &sel);
}
