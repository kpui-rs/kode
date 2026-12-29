// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-pane terminal split emission rendering independent leaf mirrors without crosstalk.

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter, StyleId};

use super::projection::{RowOverlays, format_line_with_cursor, project_row_decorations_with_overlays};
use super::{TerminalEmitExtras, emit_styled_text};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::messages::terminal_g1::RAW_RESET_SPLIT_BASE;
use crate::workbench_app::terminal::TerminalSplitPaneView;
use crate::workbench_app::terminal::find::TerminalFindMatch;
use crate::workbench_app::terminal::layout_state::SplitAxis;
use crate::workbench_app::terminal::links::visible_link_ranges;
use crate::workbench_app::terminal::TerminalSelection;

/// Minimum width or height (logical px) reserved for each split terminal pane.
const MIN_PANE_PX: f32 = 80.0;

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
    split_ratio: f32,
    focused: bool,
    visible_budget: usize,
    switch_session_route: Option<Route<u64>>,
    extras: &TerminalEmitExtras<'_>,
    node: NodeKey,
) {
    let orientation = axis.unwrap_or(SplitAxis::Vertical);
    let container_style = match orientation {
        SplitAxis::Vertical => context.styles.shell.frame.topbar_group,
        SplitAxis::Horizontal => context.styles.shell.editor.lines_col,
    };
    let pane_rows = match orientation {
        SplitAxis::Vertical => visible_budget.max(1),
        SplitAxis::Horizontal => (visible_budget / panes.len().max(1)).max(1),
    };
    let safe_ratio = if split_ratio.is_finite() {
        split_ratio.clamp(0.15, 0.85)
    } else {
        0.5
    };
    let first_extent = compute_first_pane_extent_px(context, orientation, panes.len(), safe_ratio);
    writer.container(node, container_style, |writer| {
        for (idx, pane) in panes.iter().enumerate() {
            if idx > 0 {
                let divider_idx = idx - 1;
                emit_split_divider(writer, context, node, orientation, divider_idx);
            }
            let pane_node = node.child(500 + idx as u64);
            writer.begin_container(pane_node, context.styles.shell.editor.lines_col);
            if idx == 0
                && panes.len() == 2
                && let Some(extent) = first_extent
            {
                let (w, h, flags) = match orientation {
                    SplitAxis::Vertical => (extent, 0.0, LayoutOverrideFlags::FIXED_W),
                    SplitAxis::Horizontal => (0.0, extent, LayoutOverrideFlags::FIXED_H),
                };
                if let Ok(ov) = LayoutOverride::new_checked(w, h, 0.0, 0.0, flags) {
                    writer.set_layout_override(ov);
                }
            }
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
                        selection: pane.selection.as_ref(),
                        find_matches: &pane.find_matches,
                    },
                    extras,
                );
            }
            writer.end();
        }
    });
}

/// Emits the draggable/double-click-resettable divider separating two split terminal panes.
fn emit_split_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    grid_node: NodeKey,
    orientation: SplitAxis,
    divider_idx: usize,
) {
    let gap = crate::workbench_app::chrome::tokens::PANEL_GAP.max(4.0);
    let (hit_style, line_style, gw, gh, flags) = match orientation {
        SplitAxis::Vertical => (
            context.styles.splitters.vertical_hit,
            context.styles.splitters.vertical_line,
            gap,
            0.0,
            LayoutOverrideFlags::FIXED_W,
        ),
        SplitAxis::Horizontal => (
            context.styles.splitters.horizontal_hit,
            context.styles.splitters.horizontal_line,
            0.0,
            gap,
            LayoutOverrideFlags::FIXED_H,
        ),
    };
    let sep_node = grid_node.child(450 + divider_idx as u64);
    writer.begin_container(sep_node, hit_style);
    if let Ok(ov) = LayoutOverride::new_checked(gw, gh, 0.0, 0.0, flags) {
        writer.set_layout_override(ov);
    }
    writer.on_double_click(
        context
            .routes
            .terminal_g1
            .bind(RAW_RESET_SPLIT_BASE + divider_idx as u64),
    );
    writer.begin_container(sep_node.child(1), line_style);
    writer.end();
    writer.end();
}

/// Computes the primary pane extent in logical pixels respecting `MIN_PANE_PX` (`80 px`).
fn compute_first_pane_extent_px(
    context: &RenderContext<'_>,
    orientation: SplitAxis,
    pane_count: usize,
    ratio: f32,
) -> Option<f32> {
    if pane_count != 2 {
        return None;
    }
    let gap = crate::workbench_app::chrome::tokens::PANEL_GAP.max(4.0);
    let total = match orientation {
        SplitAxis::Vertical => (context.viewport.width.0 - 96.0 - gap).max(0.0),
        SplitAxis::Horizontal => (240.0 - gap).max(0.0),
    };
    if total < MIN_PANE_PX * 2.0 {
        return None;
    }
    Some((total * ratio).clamp(MIN_PANE_PX, total - MIN_PANE_PX))
}

/// Per-row emission inputs inside one split terminal leaf pane.
struct SplitRow<'a> {
    line: &'a str,
    runs: &'a [crate::workbench_app::terminal::AnsiStyleRun],
    abs_row: usize,
    cursor_col: Option<usize>,
    cursor_style: StyleId,
    base_style: StyleId,
    selection: Option<&'a TerminalSelection>,
    find_matches: &'a [(TerminalFindMatch, bool)],
}

/// Emits one monospace row inside a split terminal leaf with its own selection, find, ANSI, and links.
fn emit_split_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    row: SplitRow<'_>,
    extras: &TerminalEmitExtras<'_>,
) {
    let link_ranges = visible_link_ranges(row.line);
    let overlays = RowOverlays {
        find_matches: row.find_matches,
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
                row.selection,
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
                row.selection,
                overlays,
            );
            emit_styled_text(writer, node.child(2), row.line, row.base_style, &spans, &highlights);
        }
    });
}
