// @author kongweiguang
#![deny(unsafe_code)]

//! Code-folding state projection, caret grapheme snapping, and editor chrome strip emission.

use kpui::prelude::{NodeKey, SlotWriter};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::folding_minimap::{FoldRange, FoldState, detect_fold_ranges};
use super::helpers::{emit_minimap, emit_scrollbar};
use crate::workbench_app::controller::editor_line_budget;
use crate::workbench_app::emit::common::RenderContext;

/// Builds document-line-indexed fold ranges and synced fold state for visible editor lines.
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

/// Emits optional clickable density minimap and proportional overlay scrollbar beside editor lines.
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
    let visible_lines = editor_line_budget(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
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
