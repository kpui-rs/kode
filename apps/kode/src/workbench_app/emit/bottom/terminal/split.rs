// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-pane terminal split emission rendering independent leaf mirrors without crosstalk.

use kpui::prelude::{NodeKey, Route, SlotWriter, StyleId};

use super::projection::{RowOverlays, format_line_with_cursor, project_row_decorations_with_overlays};
use super::{TerminalEmitExtras, emit_styled_text};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::terminal::TerminalSplitPaneView;
use crate::workbench_app::terminal::layout_state::SplitAxis;
use crate::workbench_app::terminal::links::visible_link_ranges;

/// Emits two or more split terminal leaf panes side-by-side (`Vertical`) or stacked (`Horizontal`).
#[allow(
    clippy::too_many_arguments,
    reason = "matches emit_grid_body parameters without allocating an intermediate wrapper"
)]
pub(super) fn emit_split_grid(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panes: &[TerminalSplitPaneView],
    axis: Option<SplitAxis>,
    focused: bool,
    visible_budget: usize,
    switch_session_route: Option<Route<u64>>,
    extras: &TerminalEmitExtras<'_>,
    node: NodeKey,
) {
    let container_style = match axis.unwrap_or(SplitAxis::Vertical) {
        SplitAxis::Vertical => context.styles.shell.frame.topbar_group,
        SplitAxis::Horizontal => context.styles.shell.editor.lines_col,
    };
    let pane_rows = match axis.unwrap_or(SplitAxis::Vertical) {
        SplitAxis::Vertical => visible_budget.max(1),
        SplitAxis::Horizontal => (visible_budget / panes.len().max(1)).max(1),
    };
    writer.container(node, container_style, |writer| {
        for (idx, pane) in panes.iter().enumerate() {
            if idx > 0 {
                let gap = crate::workbench_app::chrome::tokens::PANEL_GAP;
                let (gw, gh, flags) = match axis.unwrap_or(SplitAxis::Vertical) {
                    SplitAxis::Vertical => (gap, 0.0, kpui::prelude::LayoutOverrideFlags::FIXED_W),
                    SplitAxis::Horizontal => (0.0, gap, kpui::prelude::LayoutOverrideFlags::FIXED_H),
                };
                let sep_node = node.child(450 + idx as u64);
                writer.begin_container(sep_node, context.styles.shell.dock.body);
                if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(gw, gh, 0.0, 0.0, flags) {
                    writer.set_layout_override(ov);
                }
                writer.end();
                let sep_pad = node.child(470 + idx as u64);
                writer.begin_container(sep_pad, context.styles.shell.dock.body);
                if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(gw, gh, 0.0, 0.0, flags) {
                    writer.set_layout_override(ov);
                }
                writer.end();
            }
            let pane_node = node.child(500 + idx as u64);
            writer.begin_container(pane_node, context.styles.shell.editor.lines_col);
            if let Some(route) = switch_session_route {
                writer.on_click(route.bind(pane.id.raw()));
            }
            let header_fg = if pane.active && focused {
                context.styles.text.accent
            } else if pane.active {
                context.styles.text.white
            } else {
                context.styles.text.dim
            };
            writer.text_styled(pane_node.child(1), header_fg, &pane.label);
            let cursor_style = if pane.active && focused {
                context.styles.text.accent
            } else {
                context.styles.text.dim
            };
            let base_style = extras
                .palette
                .map_or(context.styles.syntax.body, |p| p.fg[0]);
            for (row_idx, line) in pane.lines.iter().take(pane_rows).enumerate() {
                let row_node = pane_node.child(100 + row_idx as u64);
                let runs = pane.style_runs.get(row_idx).map_or(&[][..], Vec::as_slice);
                let cursor_col = pane
                    .cursor
                    .and_then(|(c_row, c_col)| (c_row == row_idx).then_some(c_col));
                emit_split_row(
                    writer,
                    context,
                    row_node,
                    SplitRow {
                        line,
                        runs,
                        abs_row: pane.first_abs_row.saturating_add(row_idx),
                        cursor_col,
                        cursor_style,
                        base_style,
                    },
                    extras,
                );
            }
            writer.end();
        }
    });
}

/// Per-row emission inputs inside one split terminal leaf pane.
struct SplitRow<'a> {
    line: &'a str,
    runs: &'a [crate::workbench_app::terminal::AnsiStyleRun],
    abs_row: usize,
    cursor_col: Option<usize>,
    cursor_style: StyleId,
    base_style: StyleId,
}

/// Emits one monospace row inside a split terminal leaf with ANSI colors and clickable underlines.
fn emit_split_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    row: SplitRow<'_>,
    extras: &TerminalEmitExtras<'_>,
) {
    let link_ranges = visible_link_ranges(row.line);
    let overlays = RowOverlays {
        find_matches: &[],
        link_ranges: &link_ranges,
    };
    writer.container(node, context.styles.shell.editor.row, |writer| {
        if let Some(col) = row.cursor_col {
            let (rendered, cursor_range) = format_line_with_cursor(row.line, col);
            let (spans, highlights) = project_row_decorations_with_overlays(
                &rendered,
                row.runs,
                row.abs_row,
                Some((cursor_range, row.cursor_style)),
                extras.palette,
                None,
                overlays,
            );
            emit_styled_text(writer, node.child(2), &rendered, row.base_style, &spans, &highlights);
        } else if row.line.is_empty() {
            writer.text_static(node.child(2), row.base_style, "");
        } else {
            let (spans, highlights) = project_row_decorations_with_overlays(
                row.line,
                row.runs,
                row.abs_row,
                None,
                extras.palette,
                None,
                overlays,
            );
            emit_styled_text(writer, node.child(2), row.line, row.base_style, &spans, &highlights);
        }
    });
}
