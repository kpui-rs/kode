// @author kongweiguang
#![deny(unsafe_code)]

//! Visible editor row loop extracted from `emit/editor.rs` to keep both modules under 500 lines.
//!
//! Uses `FoldingMap::is_line_hidden` (`O(log R)`) and `FoldingMap::regions_in_line_range`
//! (`O(log R + K)`) directly so hot frames allocate zero `Vec<FoldRange>` and perform zero
//! full-document linear scans.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::common::RenderContext;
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
    let folding = &context.view.folding;
    let lines = &context.view.editor_lines;
    let mut vis_texts: Vec<&str> = Vec::with_capacity(lines.len());
    let mut cursor_vis_idx = 0_usize;
    for line in lines.iter() {
        let phys = line.number.saturating_sub(1);
        if folding.is_line_hidden(phys) {
            continue;
        }
        if line.number == context.view.cursor_line {
            cursor_vis_idx = vis_texts.len();
        }
        vis_texts.push(line.text.as_str());
    }
    let guides = folding_minimap::compute_indent_guides(
        &vis_texts,
        cursor_vis_idx,
        usize::from(context.tab_spaces.max(1)),
    );
    let first_phys = lines.first().map_or(0, |l| l.number.saturating_sub(1));
    let last_phys = lines.last().map_or(first_phys, |l| l.number.saturating_sub(1));
    let visible_regions = folding.regions_in_line_range(first_phys..last_phys.saturating_add(1));
    let conflict_roles =
        crate::workbench_app::emit::diff::inline_conflict::classify_visible_conflict_lines(lines);
    let conflict_remaining =
        crate::workbench_app::emit::diff::inline_conflict::count_visible_conflict_headers(
            &conflict_roles,
        );
    let mut region_cursor = 0_usize;
    let mut remaining_word_hits = super::word_highlight::MAX_MATCHES_PER_VIEWPORT;
    let (mut emitted_rows, mut vis_idx) = (0_usize, 0_usize);
    for (line_idx, line) in lines.iter().enumerate() {
        let phys = line.number.saturating_sub(1);
        if folding.is_line_hidden(phys) {
            continue;
        }
        if row_budget > 0 && emitted_rows >= row_budget {
            break;
        }
        let conflict_info = conflict_roles.get(line_idx).copied().flatten();
        if let Some(block_idx) = conflict_info.and_then(|c| c.header_block_index) {
            emit_inline_conflict_header(writer, context, lines_node, block_idx, conflict_remaining);
            emitted_rows = emitted_rows.saturating_add(1);
        }
        let conflict_tint = conflict_tint_style(context, conflict_info);
        let remaining = if row_budget > 0 {
            row_budget.saturating_sub(emitted_rows)
        } else {
            usize::MAX
        };
        while visible_regions
            .get(region_cursor)
            .is_some_and(|r| r.start_line() < phys)
        {
            region_cursor += 1;
        }
        let chevron = visible_regions
            .get(region_cursor)
            .filter(|r| r.start_line() == phys)
            .map(|r| (r.is_collapsed(), r.end_line().saturating_add(1) as usize));
        let row_guides = guides.get(vis_idx).map_or(&[][..], Vec::as_slice);
        let emitted = emit_line(
            writer, context, line, lines_node, remaining, overlay, hl_styles, hl_budget,
            &mut remaining_word_hits, chevron, row_guides, cell_w, conflict_tint,
        );
        emitted_rows = emitted_rows.saturating_add(emitted);
        vis_idx += 1;
    }
}

/// Emits the 4-button inline Git conflict action strip above a `<<<<<<<` marker line.
fn emit_inline_conflict_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    lines_node: NodeKey,
    block_idx: usize,
    remaining: usize,
) {
    use crate::workbench_app::emit::diff::inline_conflict::{
        emit_editor_inline_conflict_bar, pack_inline_conflict_action,
    };
    let route = context.routes.lsp_w9.inline_conflict_action;
    emit_editor_inline_conflict_bar(
        writer,
        context,
        lines_node.child(2_000_000 + block_idx as u64),
        remaining,
        [
            Some(route.bind(pack_inline_conflict_action(block_idx, 0))),
            Some(route.bind(pack_inline_conflict_action(block_idx, 1))),
            Some(route.bind(pack_inline_conflict_action(block_idx, 2))),
            Some(route.bind(pack_inline_conflict_action(block_idx, 3))),
        ],
    );
}

/// Resolves the background tint style for a line inside a Current or Incoming conflict hunk.
fn conflict_tint_style(
    context: &RenderContext<'_>,
    info: Option<crate::workbench_app::emit::diff::inline_conflict::VisibleConflictRow>,
) -> Option<kpui::prelude::StyleId> {
    use crate::workbench_app::emit::diff::inline_conflict::InlineConflictLineRole;
    info.and_then(|c| match c.role {
        InlineConflictLineRole::Current => Some(context.styles.shell.git_diff.diff_half_pane_del),
        InlineConflictLineRole::Incoming => Some(context.styles.shell.git_diff.diff_half_pane_add),
        InlineConflictLineRole::Marker => None,
    })
}
