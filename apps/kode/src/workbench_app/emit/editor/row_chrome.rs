// @author kongweiguang
#![deny(unsafe_code)]

//! Code-folding state projection, SVG chevron helper, caret grapheme snapping, and editor strips.

use crate::icons::KodeIcon;
#[cfg(test)]
use kode_editor::FoldingMap;
use kpui::prelude::{NodeKey, Route, SemanticRole, SlotWriter, StyleId};
use kpui::types::text_span::compute_grapheme_boundaries;

#[cfg(test)]
use super::folding_minimap::FoldRange;
use super::helpers::emit_scrollbar;
use crate::workbench_app::emit::common::RenderContext;

/// Projects 1-based emission ranges from a full-document `FoldingMap` (single fold source).
#[cfg(test)]
#[must_use]
pub(crate) fn fold_ranges_from_map(map: &FoldingMap) -> Vec<FoldRange> {
    map.regions()
        .iter()
        .map(|region| FoldRange {
            start_line: region.start_line().saturating_add(1) as usize,
            end_line: region.end_line().saturating_add(1) as usize,
            collapsed: region.is_collapsed(),
        })
        .collect()
}

/// Input descriptor for emitting a `16px`-slot SVG fold chevron button.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FoldChevronArgs {
    pub(crate) line_number: u64,
    pub(crate) collapsed: bool,
    pub(crate) end_line: usize,
    pub(crate) fold_slot_style: StyleId,
    pub(crate) icon_style: StyleId,
    pub(crate) row_height_px: f32,
    pub(crate) toggle_route: Route<u64>,
}

/// Side length of the fold chevron SVG icon inside its `16px` pointer slot.
pub(crate) const FOLD_CHEVRON_ICON_PX: f32 = 11.0;

/// Emits a `11.0px` vector SVG chevron icon inside a fixed `16px` pointer slot.
pub(crate) fn emit_fold_chevron_svg(
    writer: &mut SlotWriter,
    node: NodeKey,
    args: FoldChevronArgs,
) {
    let icon = if args.collapsed {
        KodeIcon::ChevronRight
    } else {
        KodeIcon::ChevronDown
    };
    let packed = (args.line_number << 32) | (args.end_line as u64 & 0xFFFF_FFFF); // TOKEN-ALLOW: 32-bit packed line range mask
    writer.begin_container(node, args.fold_slot_style);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        16.0,
        args.row_height_px,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.on_click(args.toggle_route.bind(packed));
    writer.icon_source(node.child(1), icon.source(), args.icon_style);
    if let Ok(icon_ov) = kpui::prelude::LayoutOverride::new_checked(
        FOLD_CHEVRON_ICON_PX,
        FOLD_CHEVRON_ICON_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(icon_ov);
    }
    writer.end();
}

/// Emits the reserved `7px` Git gutter slot using a pointer style only when clickable.
pub(super) fn emit_gutter_git_slot(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    slot_node: NodeKey,
    line_number: u64,
    git_status: Option<super::gutter_bars::GitLineStatus>,
    hl_styles: &super::highlight_styles::EditorHighlightStyles,
) {
    let act = git_status.and_then(|_| super::gutter_diff::gutter_bar_click_action(context, line_number));
    let slot_style = if act.is_some() {
        context.styles.shell.editor.tab_close
    } else {
        context.styles.shell.frame.fit_row
    };
    writer.begin_container(slot_node, slot_style);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        7.0,
        context.editor_font_tier.row_height_px,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    if let Some(status) = git_status {
        super::gutter_bars::emit_gutter_bar_clickable(
            writer,
            context,
            slot_node.child(1),
            status,
            hl_styles,
            act,
        );
    }
    writer.end();
}

/// Fixed horizontal gap (`6px`) separating a folded header line from its `...` pill badge.
pub(crate) const FOLD_PILL_GAP_PX: f32 = 6.0;
/// Fixed horizontal space between the right edge of `gutter` and the left edge of `line_num_col`
/// (`pad_right = 4px`, `git_slot = 7px`, `fold_slot = 16px`, two `6px` inter-slot gaps = `39px`).
pub(crate) const GUTTER_RIGHT_CHROME_W: f32 = 4.0 + 7.0 + 6.0 + 16.0 + 6.0;

/// Geometry and style inputs for emitting one fixed-width right-aligned line-number column.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineNumberColArgs {
    pub(crate) line_number: u64,
    pub(crate) show_number: bool,
    pub(crate) col_w: f32,
    pub(crate) row_h: f32,
    pub(crate) container_style: StyleId,
    pub(crate) text_style: StyleId,
}

/// Emits the fixed-width right-aligned line-number column (`row_node.child(2)`).
///
/// Reserving identical `col_w` across every row (including wrapped continuations where
/// `show_number` is `false`) guarantees razor-straight alignment for both line numbers and any
/// preceding `176px` blame gutter column across digit steps such as `9 -> 10`.
pub(crate) fn emit_line_number_col(
    writer: &mut SlotWriter,
    node: NodeKey,
    args: LineNumberColArgs,
) {
    writer.begin_container(node, args.container_style);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        args.col_w,
        args.row_h,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    if args.show_number {
        let number = args.line_number.to_string();
        writer.text_styled(node.child(1), args.text_style, &number);
    }
    writer.end();
}

/// Emits the clickable rounded inline `...` pill badge immediately after a folded header line.
#[allow(clippy::too_many_arguments, reason = "Direct emission params avoid per-row allocations")]
pub(crate) fn emit_collapsed_pill(
    writer: &mut SlotWriter,
    gap_node: NodeKey,
    node: NodeKey,
    line_number: u64,
    end_line: usize,
    gap_style: StyleId,
    pill_style: StyleId,
    text_style: StyleId,
    toggle_route: Route<u64>,
) {
    let hidden = end_line.saturating_sub(line_number as usize);
    let a11y_label = format!("... ({hidden} lines)");
    let packed = (line_number << 32) | (end_line as u64 & 0xFFFF_FFFF); // TOKEN-ALLOW: 32-bit packed line range mask
    writer.begin_container(gap_node, gap_style);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        FOLD_PILL_GAP_PX,
        1.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    writer.begin_container(node, pill_style);
    writer.a11y(SemanticRole::Button, &a11y_label);
    writer.on_click(toggle_route.bind(packed));
    writer.text_styled(node.child(1), text_style, "...");
    writer.end();
}

/// Emits the proportional overlay scrollbar beside editor lines, bounded by `split_width_px`.
pub(super) fn emit_editor_chrome_strips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    split_width_px: Option<f32>,
) {
    if !context.view.has_active_document
        || context.view.editor_error.is_some()
        || context.view.editor_lines.is_empty()
    {
        return;
    }
    let visible_lines = context.view.pane_heights.editor_visible_lines_with_row_height(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        context.editor_font_tier.row_height_px,
    ) as usize;
    let first_physical = context
        .view
        .editor_lines
        .first()
        .map_or(0, |line| line.number.saturating_sub(1));
    let first_row = context.view.folding.display_row(first_physical).unwrap_or(0) as usize;
    let total_rows = context.view.editor_display_rows.max(1) as usize;
    // Emit the unified 14px track background + left divider + marks first so the single
    // overlay scrollbar thumb renders crisply on top inside that exact same 14px track.
    super::overview_ruler::emit_editor_overview_ruler(
        writer,
        context,
        node.child(31),
        visible_lines,
        total_rows,
    );
    if total_rows > visible_lines && visible_lines > 0 {
        emit_scrollbar(
            writer,
            context,
            node.child(30),
            first_row,
            visible_lines,
            total_rows,
            split_width_px,
        );
    }
}

/// Snaps a slice-local byte offset down to a valid UTF-8 grapheme boundary for `TextHighlight::caret`.
pub(super) fn snap_caret_byte(text: &str, cursor_byte: usize) -> usize {
    if text.is_empty() || cursor_byte == 0 {
        return 0;
    }
    let bounds = compute_grapheme_boundaries(text);
    let idx = bounds.partition_point(|&b| b <= cursor_byte.min(text.len()));
    if idx == 0 { 0 } else { bounds[idx - 1] }
}

/// Caret style IDs for `"line"`, `"block"`, and `"underline"` modes (`CR-06`).
#[derive(Clone, Copy, Debug)]
pub(super) struct CaretStyleSet {
    pub(super) line: StyleId,
    pub(super) block: StyleId,
    pub(super) underline: StyleId,
}

/// Emits caret highlights using the configured cursor style (`"line" | "block" | "underline"`, `CR-06`).
pub(super) fn collect_row_caret_highlights_styled(
    text: &str,
    local_cursor: Option<usize>,
    slice_start_doc: u64,
    extra_doc_carets: &[u64],
    styles: CaretStyleSet,
    cursor_style_mode: &str,
) -> Vec<kpui::prelude::TextHighlight> {
    let mut out = Vec::new();
    let bounds = if cursor_style_mode == "line" || text.is_empty() {
        Vec::new()
    } else {
        compute_grapheme_boundaries(text)
    };
    let push_caret = |out: &mut Vec<kpui::prelude::TextHighlight>, byte_off: usize| {
        let snapped = snap_caret_byte(text, byte_off);
        let hl = if cursor_style_mode == "block" || cursor_style_mode == "underline" {
            let idx = bounds.partition_point(|&b| b <= snapped);
            if let Some(&next_b) = bounds.get(idx)
                && next_b > snapped
            {
                let style = if cursor_style_mode == "block" {
                    styles.block
                } else {
                    styles.underline
                };
                // Both modes use `Background` so Block is translucent and Underline draws a crisp
                // `2px` solid bottom border without disappearing on thin DPI rounding.
                kpui::prelude::TextHighlight::new_checked(
                    snapped as u32,
                    next_b as u32,
                    style,
                    kpui::types::text_highlight::TextHighlightKind::Background,
                )
                .unwrap_or_else(|_| kpui::prelude::TextHighlight::caret(snapped as u32, styles.line))
            } else {
                kpui::prelude::TextHighlight::caret(snapped as u32, styles.line)
            }
        } else {
            kpui::prelude::TextHighlight::caret(snapped as u32, styles.line)
        };
        out.push(hl);
    };
    if let Some(cursor_byte) = local_cursor {
        push_caret(&mut out, cursor_byte);
    }
    if extra_doc_carets.is_empty() {
        return out;
    }
    let slice_end_doc = slice_start_doc.saturating_add(text.len() as u64);
    let primary_snapped = local_cursor.map(|c| snap_caret_byte(text, c));
    for &doc_off in extra_doc_carets {
        if doc_off < slice_start_doc || doc_off > slice_end_doc {
            continue;
        }
        let snapped = snap_caret_byte(text, (doc_off - slice_start_doc) as usize);
        if Some(snapped) == primary_snapped {
            continue;
        }
        push_caret(&mut out, snapped);
    }
    out
}

/// Emits a compact gutter diagnostic dot (`●`) out of flex flow so it never shifts line numbers
/// or the blame gutter column.
pub(super) fn emit_gutter_diagnostic_dot(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    severity: crate::workbench_app::lsp::sync::DiagnosticSeverityKind,
    dot_x: f32,
    row_h: f32,
) {
    use crate::workbench_app::lsp::sync::DiagnosticSeverityKind;
    let style = match severity {
        DiagnosticSeverityKind::Error => context.styles.text.error,
        DiagnosticSeverityKind::Warning => context.styles.text.warn,
        DiagnosticSeverityKind::Info => context.styles.text.accent,
        DiagnosticSeverityKind::Hint => context.styles.text.dim,
    };
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    kpui::kit::LocalOffset::apply_box(writer, dot_x, 0.0, 8.0, row_h);
    writer.text_styled(node.child(1), style, "●");
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_ranges_from_map_projects_collapsed_ranges() {
        let mut map = FoldingMap::from_lines(["fn demo() {", "    let a = 1;", "    let b = 2;", "}"]);
        assert!(!map.regions().is_empty());
        let start = map.regions()[0].start_line().saturating_add(1) as usize;
        let end = map.regions()[0].end_line().saturating_add(1) as usize;
        let _ = map.fold(map.regions()[0].start_line());
        let ranges = fold_ranges_from_map(&map);
        assert_eq!(ranges[0].start_line, start);
        assert_eq!(ranges[0].end_line, end);
        assert!(ranges[0].collapsed);
    }

    #[test]
    fn cursor_style_modes_emit_caret_block_and_underline_highlights() {
        use kpui::types::text_highlight::TextHighlightKind;
        let styles = CaretStyleSet {
            line: StyleId(1),
            block: StyleId(2),
            underline: StyleId(3),
        };
        let line = collect_row_caret_highlights_styled("abc", Some(1), 0, &[], styles, "line");
        assert_eq!((line[0].kind(), line[0].style()), (TextHighlightKind::Caret, styles.line));
        let block = collect_row_caret_highlights_styled("abc", Some(1), 0, &[], styles, "block");
        assert_eq!((block[0].kind(), block[0].style()), (TextHighlightKind::Background, styles.block));
        assert_eq!((block[0].start_byte(), block[0].end_byte()), (1, 2));
        let under = collect_row_caret_highlights_styled("hé", Some(1), 0, &[], styles, "underline");
        assert_eq!((under[0].kind(), under[0].style()), (TextHighlightKind::Background, styles.underline));
        assert_eq!((under[0].start_byte(), under[0].end_byte()), (1, 3));
        // End-of-line safely falls back to a vertical caret bar so cursor stays visible.
        let eol = collect_row_caret_highlights_styled("abc", Some(3), 0, &[], styles, "block");
        assert_eq!((eol[0].kind(), eol[0].style()), (TextHighlightKind::Caret, styles.line));
    }
}
