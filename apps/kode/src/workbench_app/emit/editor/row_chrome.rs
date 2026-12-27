// @author kongweiguang
#![deny(unsafe_code)]

//! Code-folding state projection, SVG chevron helper, caret grapheme snapping, and editor strips.

#[cfg(test)]
use std::collections::BTreeSet;

#[cfg(test)]
use kode_editor::FoldingMap;
use kpui::prelude::{IconId, NodeKey, Route, SemanticRole, SlotWriter, StyleId};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::folding_minimap::{FoldRange, FoldState, detect_fold_ranges};
use super::helpers::{emit_minimap, emit_scrollbar};
use crate::workbench_app::emit::common::RenderContext;

/// Builds document-line-indexed fold ranges from a full-document `FoldingMap` while retaining collapse anchors.
#[cfg(test)]
#[must_use]
pub(crate) fn build_doc_folds_from_map(
    map: &FoldingMap,
    collapsed_anchors: &BTreeSet<usize>,
) -> (Vec<FoldRange>, FoldState) {
    let ranges: Vec<FoldRange> = map
        .regions()
        .iter()
        .map(|r| FoldRange {
            start_line: r.start_line().saturating_add(1) as usize,
            end_line: r.end_line().saturating_add(1) as usize,
        })
        .collect();
    let mut folds = FoldState::default();
    for range in &ranges {
        if collapsed_anchors.contains(&range.start_line) {
            folds.toggle_range(range.start_line, range.end_line);
        }
    }
    (ranges, folds)
}

/// Builds document-line-indexed fold ranges and synced fold state for visible editor lines.
///
/// Preserves off-viewport collapsed regions stored on `W10State::editor_folds` so scrolling past
/// the header of a long block keeps its fold range intact.
pub(super) fn build_doc_folds(context: &RenderContext<'_>) -> (Vec<FoldRange>, FoldState) {
    let lines = &context.view.editor_lines;
    let text_refs: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    let base_line = lines.first().map_or(1, |l| l.number as usize);
    let ranges: Vec<FoldRange> = detect_fold_ranges(&text_refs)
        .into_iter()
        .map(|r| FoldRange {
            start_line: base_line.saturating_add(r.start_line),
            end_line: base_line.saturating_add(r.end_line),
        })
        .collect();
    let vis_end = base_line.saturating_add(lines.len().saturating_sub(1));
    let mut folds = context
        .w10
        .and_then(|w| w.editor_folds.get(&context.view.active_path))
        .cloned()
        .unwrap_or_default();
    folds.sync_visible_ranges(&ranges, base_line, vis_end);
    (ranges, folds)
}

/// Input descriptor for emitting a `10.0px` SVG fold chevron button.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FoldChevronArgs {
    pub(crate) line_number: u64,
    pub(crate) collapsed: bool,
    pub(crate) end_line: usize,
    pub(crate) fold_slot_style: StyleId,
    pub(crate) icon_style: StyleId,
    pub(crate) toggle_route: Route<u64>,
}

/// Emits a `10.0px` vector SVG chevron icon replacing ASCII `>`/`v` fold indicators.
pub(crate) fn emit_fold_chevron_svg(
    writer: &mut SlotWriter,
    node: NodeKey,
    args: FoldChevronArgs,
) {
    let icon = if args.collapsed {
        IconId::ChevronRight
    } else {
        IconId::ChevronDown
    };
    let packed = (args.line_number << 32) | (args.end_line as u64 & 0xFFFF_FFFF); // TOKEN-ALLOW: 32-bit packed line range mask
    writer.begin_container(node, args.fold_slot_style);
    writer.on_click(args.toggle_route.bind(packed));
    writer.icon(node.child(1), icon, args.icon_style);
    writer.end();
}

/// Emits the inline collapsed summary pill (`⋯ N lines`) after a folded header line.
pub(crate) fn emit_collapsed_pill(
    writer: &mut SlotWriter,
    node: NodeKey,
    line_number: u64,
    end_line: usize,
    pill_style: StyleId,
    text_style: StyleId,
    toggle_route: Route<u64>,
) {
    let hidden = end_line.saturating_sub(line_number as usize);
    let label = format!(" ⋯ {hidden} lines ");
    let packed = (line_number << 32) | (end_line as u64 & 0xFFFF_FFFF); // TOKEN-ALLOW: 32-bit packed line range mask
    writer.begin_container(node, pill_style);
    writer.a11y(SemanticRole::Button, &label);
    writer.on_click(toggle_route.bind(packed));
    writer.text_styled(node.child(1), text_style, &label);
    writer.end();
}

/// Emits optional clickable document-wide minimap and proportional overlay scrollbar beside editor lines.
pub(super) fn emit_editor_chrome_strips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    if !context.view.has_active_document
        || context.view.editor_error.is_some()
        || context.view.editor_lines.is_empty()
    {
        return;
    }
    if context.shell.settings.minimap {
        emit_minimap(writer, context, node.child(20));
    }
    let visible_lines = context.view.pane_heights.editor_visible_lines_with_row_height(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        context.editor_font_tier.row_height_px,
    ) as usize;
    let first_line = context
        .view
        .editor_lines
        .first()
        .map_or(0, |line| line.number.saturating_sub(1) as usize);
    let total_hint = (context.view.editor_total_lines as usize)
        .max(first_line.saturating_add(context.view.editor_lines.len()));
    if total_hint > visible_lines && visible_lines > 0 {
        emit_scrollbar(
            writer,
            context,
            node.child(30),
            first_line,
            visible_lines,
            total_hint,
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

/// Emits inline inlay hints as trailing ghost text so buffer offsets and caret math never shift.
pub(super) fn emit_inline_inlay_hints(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    line_number: u64,
) {
    let Some(bridge) = context.lsp_bridge else {
        return;
    };
    let hints = bridge.intel().inlay_hints_for_line(line_number);
    if hints.is_empty() {
        return;
    }
    let mut ghost = String::new();
    for hint in hints.into_iter().take(6) {
        ghost.push_str("  ");
        ghost.push_str(&hint.label);
    }
    writer.text_styled(node, context.styles.text.dim, &ghost);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_doc_folds_from_map_preserves_collapse_anchors() {
        let map = FoldingMap::from_lines(["fn demo() {", "    let a = 1;", "    let b = 2;", "}"]);
        assert!(!map.regions().is_empty());
        let first_start = map.regions()[0].start_line().saturating_add(1) as usize;
        let first_end = map.regions()[0].end_line().saturating_add(1) as usize;
        let mut anchors = BTreeSet::new();
        anchors.insert(first_start);
        let (ranges, folds) = build_doc_folds_from_map(&map, &anchors);
        assert_eq!(ranges[0].start_line, first_start);
        assert_eq!(ranges[0].end_line, first_end);
        assert!(folds.is_line_hidden(first_start + 1));
        assert!(!folds.is_line_hidden(first_start));
    }

    #[test]
    fn settings_default_disables_live_minimap() {
        assert!(!crate::workbench_app::shell_state::SettingsState::default().minimap);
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
