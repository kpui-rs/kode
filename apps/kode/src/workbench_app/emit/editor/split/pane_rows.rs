// @author kongweiguang
#![deny(unsafe_code)]

//! Parity row emission for split editor panes (fold chevrons, word wrap, carets, IME, guides).

use kpui::prelude::{NodeKey, SlotWriter, TextHighlight};

use super::super::decorations::emit_row_indent_guides;
use super::super::folding_minimap::IndentGuide;
use super::super::gutter_bars::{GitLineStatus, emit_gutter_bar};
use super::super::helpers::{
    clip_line_window_with_bounds, resolve_line_scroll_col, wrap_line_window_with_bounds,
};
use super::super::highlight_styles::EditorHighlightStyles;
use super::super::highlights::{HighlightBudget, LineOverlayRanges, compute_slice_highlights};
use super::super::ime_preedit::{EditorPreeditRow, try_emit_editor_row_preedit};
use super::super::row_chrome::{
    FoldChevronArgs, LineNumberColArgs, emit_collapsed_pill, emit_fold_chevron_svg,
    emit_line_number_col,
};
use super::SplitPaneProps;
use super::pane_chrome::{apply_fixed_width, emit_code_text_run};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::model::{EditorLineView, SyntaxSpanView};

/// Bundled layout and highlight inputs for emitting one split pane's visible rows.
pub(super) struct PaneLinesArgs<'a> {
    pub(super) lines_node: NodeKey,
    pub(super) pane_width_px: f32,
    pub(super) row_budget: usize,
    pub(super) cell_w: f32,
    pub(super) hl_styles: &'a EditorHighlightStyles,
}

/// Parameters describing one emitted visual row inside a split pane.
pub(super) struct PaneRowEmission<'a> {
    pub(super) node: NodeKey,
    pub(super) line_number: u64,
    pub(super) active: bool,
    pub(super) focused_pane: bool,
    pub(super) show_number: bool,
    pub(super) text: &'a str,
    pub(super) slice_start_doc: u64,
    pub(super) spans: &'a [SyntaxSpanView],
    pub(super) highlights: &'a [TextHighlight],
    pub(super) local_cursor: Option<usize>,
    pub(super) git_status: Option<GitLineStatus>,
    pub(super) gutter_w: f32,
    pub(super) line_num_col_w: f32,
    pub(super) hl_styles: &'a EditorHighlightStyles,
    pub(super) fold_chevron: Option<(bool, usize)>,
    pub(super) indent_guides: &'a [IndentGuide],
    pub(super) scroll_col: usize,
    pub(super) cell_w: f32,
    pub(super) hover_link: Option<(u64, u64)>,
}

/// Emits visible rows for one split pane with full feature parity to the single-pane editor.
pub(super) fn emit_pane_lines(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    args: PaneLinesArgs<'_>,
    hl_budget: &mut HighlightBudget,
) {
    let gutter_w = super::super::guides::gutter_width_px(pane.total_lines, args.cell_w);
    let line_num_col_w = super::super::guides::line_number_col_width_px(pane.total_lines, args.cell_w);
    let max_cols = ((args.pane_width_px - gutter_w - 12.0).max(80.0) / args.cell_w.max(1.0)).floor().max(16.0) as usize;
    let is_hidden = |ln: u64| pane.folding.is_some_and(|map| map.is_line_hidden(ln.saturating_sub(1)));
    let slice_regions = match (pane.folding, pane.lines.first(), pane.lines.last()) {
        (Some(map), Some(first), Some(last)) => map.regions_in_line_range(first.number.saturating_sub(1)..last.number.max(first.number)),
        _ => &[],
    };
    let vis_texts: Vec<&str> = pane.lines.iter().filter(|l| !is_hidden(l.number)).map(|l| l.text.as_str()).collect();
    let cursor_vis_idx = pane.lines.iter().filter(|l| !is_hidden(l.number)).position(|l| l.number == pane.cursor_line).unwrap_or(0);
    let guides = super::super::guides::compute_visible_indent_guides(
        &vis_texts,
        cursor_vis_idx,
        usize::from(context.tab_spaces.max(1)),
    );
    let word = super::super::word_highlight::active_word_under_caret(pane.lines, pane.cursor_line);
    let overlays = build_pane_overlays(context, pane, word.as_deref());
    let (mut emitted_rows, mut vis_idx, mut region_cursor) = (0_usize, 0_usize, 0_usize);
    for line in pane.lines {
        if is_hidden(line.number) {
            continue;
        }
        if args.row_budget > 0 && emitted_rows >= args.row_budget {
            break;
        }
        let remaining = if args.row_budget > 0 {
            args.row_budget.saturating_sub(emitted_rows)
        } else {
            usize::MAX
        };
        let line0 = line.number.saturating_sub(1);
        while region_cursor < slice_regions.len()
            && slice_regions[region_cursor].start_line() < line0
        {
            region_cursor += 1;
        }
        let chevron = slice_regions
            .get(region_cursor)
            .filter(|r| r.start_line() == line0)
            .map(|r| (r.is_collapsed(), r.end_line().saturating_add(1) as usize));
        let row_guides = guides.get(vis_idx).map_or(&[][..], Vec::as_slice);
        let git_status = pane.git_gutter.and_then(|snap| {
            snap.status_for_line(pane.active_doc_rev, pane.active_repo_gen, line.number)
        });
        let emitted = emit_split_logical_line(
            writer,
            context,
            pane,
            line,
            &args,
            remaining,
            max_cols,
            gutter_w,
            line_num_col_w,
            overlays,
            hl_budget,
            chevron,
            row_guides,
            git_status,
        );
        emitted_rows = emitted_rows.saturating_add(emitted);
        vis_idx += 1;
    }
}

fn build_pane_overlays<'a>(
    context: &'a RenderContext<'_>,
    pane: &'a SplitPaneProps<'_>,
    word_occurrence: Option<&'a str>,
) -> LineOverlayRanges<'a> {
    let extra_selections: &[(u64, u64)] = if pane.focused {
        &context.shell.w6.editor_extra_selections
    } else {
        &[]
    };
    LineOverlayRanges {
        selection: pane.selection,
        extra_selections,
        selection_focused: context.shell.window_focused && pane.focused,
        word_occurrence,
        max_word_hits: None,
        find_matches: pane.find_matches,
        active_find: pane.active_find,
        bracket_pair: pane.bracket_pair,
        hover_link: pane
            .focused
            .then(|| {
                context
                    .lsp_bridge
                    .and_then(|b| b.pointer_hover())
                    .map(|h| (h.start, h.end))
            })
            .flatten(),
        diagnostics: &context.view.problems_current,
        exact_squiggles: context
            .diagnostics_fanout
            .map_or(&[], |f| f.editor_squiggles.as_slice()),
        active_path: pane.active_path,
    }
}

#[allow(clippy::too_many_arguments, reason = "Zero-alloc split row emission")]
fn emit_split_logical_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    line: &EditorLineView,
    args: &PaneLinesArgs<'_>,
    max_rows: usize,
    max_cols: usize,
    gutter_w: f32,
    line_num_col_w: f32,
    overlays: LineOverlayRanges<'_>,
    hl_budget: &mut HighlightBudget,
    fold_chevron: Option<(bool, usize)>,
    indent_guides: &[IndentGuide],
    git_status: Option<GitLineStatus>,
) -> usize {
    let active = pane.focused && line.number == pane.cursor_line;
    if context.shell.settings.word_wrap {
        return emit_wrapped_segments(
            writer,
            context,
            pane,
            line,
            args,
            max_rows,
            max_cols,
            gutter_w,
            line_num_col_w,
            overlays,
            hl_budget,
            fold_chevron,
            indent_guides,
            git_status,
            active,
        );
    }
    let scroll_col = resolve_line_scroll_col(line, pane.scroll_col, max_cols);
    let (vis_text, vis_spans, byte_start, byte_end) =
        clip_line_window_with_bounds(&line.text, &line.spans, scroll_col, max_cols);
    let local_cursor = line
        .cursor_in_slice
        .filter(|&c| c >= byte_start && c <= byte_end)
        .map(|c| c - byte_start);
    let row_hl = compute_slice_highlights(
        line,
        vis_text,
        byte_start,
        overlays,
        args.hl_styles,
        hl_budget.remaining(),
    );
    hl_budget.consume(row_hl.len());
    emit_pane_row(
        writer,
        context,
        PaneRowEmission {
            node: kode_editor::visual_row_node_key(args.lines_node, line.number, 0),
            line_number: line.number,
            active,
            focused_pane: pane.focused,
            show_number: true,
            text: vis_text,
            slice_start_doc: line.slice_start_byte.saturating_add(byte_start as u64),
            spans: &vis_spans,
            highlights: &row_hl,
            local_cursor,
            git_status,
            gutter_w,
            line_num_col_w,
            hl_styles: args.hl_styles,
            fold_chevron,
            indent_guides,
            scroll_col,
            cell_w: args.cell_w,
            hover_link: overlays.hover_link,
        },
    );
    1
}

#[allow(clippy::too_many_arguments, reason = "Zero-alloc wrap emission")]
fn emit_wrapped_segments(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    line: &EditorLineView,
    args: &PaneLinesArgs<'_>,
    max_rows: usize,
    max_cols: usize,
    gutter_w: f32,
    line_num_col_w: f32,
    overlays: LineOverlayRanges<'_>,
    hl_budget: &mut HighlightBudget,
    fold_chevron: Option<(bool, usize)>,
    indent_guides: &[IndentGuide],
    git_status: Option<GitLineStatus>,
    active: bool,
) -> usize {
    let segments = wrap_line_window_with_bounds(&line.text, &line.spans, max_cols, context.tab_spaces as usize);
    let count = segments.len().min(max_rows.max(1));
    for (seg_idx, seg) in segments.into_iter().take(count).enumerate() {
        let local_cursor = line
            .cursor_in_slice
            .filter(|&c| c >= seg.byte_start && c <= seg.byte_end)
            .map(|c| c - seg.byte_start);
        let row_hl = compute_slice_highlights(
            line,
            seg.text,
            seg.byte_start,
            overlays,
            args.hl_styles,
            hl_budget.remaining(),
        );
        hl_budget.consume(row_hl.len());
        emit_pane_row(
            writer,
            context,
            PaneRowEmission {
                node: kode_editor::visual_row_node_key(
                    args.lines_node,
                    line.number,
                    seg_idx.min(u16::MAX as usize) as u16,
                ),
                line_number: line.number,
                active,
                focused_pane: pane.focused,
                show_number: seg_idx == 0,
                text: seg.text,
                slice_start_doc: line.slice_start_byte.saturating_add(seg.byte_start as u64),
                spans: &seg.spans,
                highlights: &row_hl,
                local_cursor,
                git_status: (seg_idx == 0).then_some(git_status).flatten(),
                gutter_w,
                line_num_col_w,
                hl_styles: args.hl_styles,
                fold_chevron: (seg_idx == 0).then_some(fold_chevron).flatten(),
                indent_guides: if seg_idx == 0 { indent_guides } else { &[] },
                scroll_col: 0,
                cell_w: args.cell_w,
                hover_link: overlays.hover_link,
            },
        );
    }
    count
}

fn emit_pane_row(writer: &mut SlotWriter, context: &RenderContext<'_>, row: PaneRowEmission<'_>) {
    let row_style = if row.active {
        context.editor_font_tier.row_active
    } else {
        context.editor_font_tier.row
    };
    writer.begin_container(row.node, row_style);
    writer.begin_container(row.node.child(1), context.editor_font_tier.gutter);
    apply_fixed_width(writer, row.gutter_w);
    if context.shell.settings.line_numbers {
        let style = if row.active {
            context.editor_font_tier.gutter_active
        } else {
            context.editor_font_tier.gutter_dim
        };
        emit_line_number_col(
            writer,
            row.node.child(2),
            LineNumberColArgs {
                line_number: row.line_number,
                show_number: row.show_number,
                col_w: row.line_num_col_w,
                row_h: context.editor_font_tier.row_height_px,
                container_style: row.hl_styles.line_num_col,
                text_style: style,
            },
        );
    }
    if let Some((collapsed, end_line)) = row.fold_chevron {
        emit_fold_chevron_svg(
            writer,
            row.node.child(8),
            FoldChevronArgs {
                line_number: row.line_number,
                collapsed,
                end_line,
                fold_slot_style: context.styles.shell.editor.tab_close,
                icon_style: if collapsed {
                    context.editor_font_tier.gutter_active
                } else {
                    context.editor_font_tier.gutter_dim
                },
                row_height_px: context.editor_font_tier.row_height_px,
                toggle_route: context.routes.w10.toggle_editor_fold,
            },
        );
    } else {
        writer.begin_container(row.node.child(8), context.editor_font_tier.fold_slot);
        writer.end();
    }
    writer.begin_container(row.node.child(7), context.styles.shell.frame.fit_row);
    apply_fixed_width(writer, 7.0);
    if let Some(status) = row.git_status {
        emit_gutter_bar(writer, row.node.child(7).child(1), status, row.hl_styles);
    }
    writer.end();
    writer.end();
    let slice_end_doc = row.slice_start_doc.saturating_add(row.text.len() as u64);
    let code_style = if row
        .hover_link
        .is_some_and(|(s, e)| s < slice_end_doc && e > row.slice_start_doc)
    {
        context.editor_font_tier.code_layer_link
    } else {
        context.editor_font_tier.code_layer
    };
    writer.container(
        row.node.child(3),
        code_style,
        |writer| emit_pane_code_layer(writer, context, &row),
    );
    writer.end();
}

fn emit_pane_code_layer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: &PaneRowEmission<'_>,
) {
    emit_row_indent_guides(
        writer,
        context,
        row.node.child(3),
        row.indent_guides,
        row.scroll_col,
        row.cell_w,
    );
    let preedit_emitted = row.focused_pane
        && try_emit_editor_row_preedit(
            writer,
            context,
            EditorPreeditRow {
                node: row.node.child(4),
                text: row.text,
                spans: row.spans,
                highlights: row.highlights,
                local_cursor: row.local_cursor,
                hl_styles: row.hl_styles,
            },
        );
    if !preedit_emitted {
        emit_code_text_run(writer, context, row);
    }
    if let Some((true, end_line)) = row.fold_chevron {
        emit_collapsed_pill(
            writer,
            row.node.child(12),
            row.node.child(5),
            row.line_number,
            end_line,
            row.hl_styles.inlay_hint_gap,
            row.hl_styles.fold_pill,
            row.hl_styles.fold_pill_text,
            context.routes.w10.toggle_editor_fold,
        );
    }
}
