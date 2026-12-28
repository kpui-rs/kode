// @author kongweiguang
#![deny(unsafe_code)]

//! Visible editor row loop extracted from `emit/editor.rs` to keep both modules under 500 lines.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::common::RenderContext;
use super::row_chrome::collect_fold_ranges;
use super::{
    EditorHighlightStyles, EditorOverlayInput, HighlightBudget, editor_row_budget, emit_line,
    folding_minimap,
};

/// Emits the bounded visible code rows after subtracting pinned sticky-header rows.
pub(crate) fn emit_visible_lines(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    lines_node: NodeKey,
    overlay: &EditorOverlayInput<'_>,
    hl_styles: &EditorHighlightStyles,
    hl_budget: &mut HighlightBudget,
    cell_w: f32,
) {
    let row_budget = editor_row_budget(context);
    let ranges = collect_fold_ranges(context);
    let is_hidden = |doc_line: usize| {
        ranges.iter().any(|range| {
            range.collapsed && doc_line > range.start_line && doc_line <= range.end_line
        })
    };
    let vis_texts: Vec<&str> = context
        .view
        .editor_lines
        .iter()
        .filter(|line| !is_hidden(line.number as usize))
        .map(|line| line.text.as_str())
        .collect();
    let cursor_vis_idx = context
        .view
        .editor_lines
        .iter()
        .filter(|line| !is_hidden(line.number as usize))
        .position(|line| line.number == context.view.cursor_line)
        .unwrap_or(0);
    let guides = folding_minimap::compute_indent_guides(
        &vis_texts,
        cursor_vis_idx,
        usize::from(context.tab_spaces.max(1)),
    );
    let (mut emitted_rows, mut vis_idx) = (0_usize, 0_usize);
    for line in &context.view.editor_lines {
        let doc_line = line.number as usize;
        if is_hidden(doc_line) {
            continue;
        }
        if row_budget > 0 && emitted_rows >= row_budget {
            break;
        }
        let remaining = if row_budget > 0 {
            row_budget.saturating_sub(emitted_rows)
        } else {
            usize::MAX
        };
        let chevron = ranges
            .iter()
            .find(|range| range.start_line == doc_line)
            .map(|range| (range.collapsed, range.end_line));
        let row_guides = guides.get(vis_idx).map_or(&[][..], Vec::as_slice);
        let emitted = emit_line(
            writer, context, line, lines_node, remaining, overlay, hl_styles, hl_budget, chevron,
            row_guides, cell_w,
        );
        emitted_rows = emitted_rows.saturating_add(emitted);
        vis_idx += 1;
    }
}
