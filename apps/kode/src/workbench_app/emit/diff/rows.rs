// @author kongweiguang

//! Bounded Side-by-Side (1:1), Top-Bottom, and Unified row emission with syntax highlighting.

use kode_git::{ConnectorKind, DiffLine, DiffRow, DiffViewLayout, DiffViewRow};
use kpui::prelude::{IconId, NodeKey, SlotWriter, StyleId};

use super::super::common::RenderContext;
use super::highlight;
use super::unified::{emit_unified, truncate_line, visual_row_count};
use crate::workbench_app::controller::{DiffViewData, GitLogController};
use crate::workbench_app::shell_state::ListViewport;

const MAX_SIDE_BY_SIDE_CHARS: usize = 54;
pub(super) const MAX_SINGLE_PANE_CHARS: usize = 108;

/// Dispatches viewport-windowed row emission while preserving snapshot-stable `DiffRowId` keys.
pub(super) fn emit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let window =
        GitLogController::visible_diff_rows(context.viewport.height.0, context.drawer, diff.layout);
    let start = diff.scroll_row.min(GitLogController::max_diff_scroll_row(
        diff.total_rows,
        window,
    ));
    writer.container(parent, styles.diff_scroll, |writer| {
        if diff.rows.is_empty() {
            writer.text_static(parent.child(1), context.styles.text.dim, "无差异");
            return;
        }
        if diff.layout == DiffViewLayout::SideBySide {
            emit_side_by_side_header(writer, context, diff, parent.child(18));
            writer.begin_container(parent.child(17), styles.diff_divider_h);
            writer.end();
        }
        let body_row = parent.child(19);
        let total_visual = visual_row_count(&diff.rows, diff.layout);
        let vp = ListViewport::new(start, window, 0, total_visual);
        let track_px = window as f32 * GitLogController::DIFF_ROW_HEIGHT_PX as f32;
        writer.container(body_row, styles.diff_body_row, |writer| {
            let body = parent.child(20);
            writer.container(body, styles.diff_scroll, |writer| match diff.layout {
                DiffViewLayout::SideBySide => {
                    emit_side_by_side(writer, context, diff, start, window, body);
                }
                DiffViewLayout::TopBottom => {
                    emit_top_bottom(writer, context, diff, start, window, body);
                }
                DiffViewLayout::Unified => {
                    emit_unified(writer, context, diff, start, window, body);
                }
            });
            if let Some(track_style) = highlight::scrollbar_track_style(styles, vp, track_px) {
                writer.container(parent.child(22), track_style, |writer| {
                    writer.begin_container(
                        parent.child(22).child(1),
                        context.styles.shell.dock.scrollbar_thumb,
                    );
                    writer.end();
                });
            }
        });
    });
}

/// Emits a pinned 50/50 revision header bar matching the razor-straight 1px center divider.
fn emit_side_by_side_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.diff_header_row, |writer| {
        writer.container(node.child(1), styles.diff_half_header, |writer| {
            writer.text_styled(
                node.child(1).child(1),
                context.styles.text.muted,
                &diff.left_header,
            );
        });
        writer.begin_container(node.child(2), styles.diff_divider_v);
        writer.end();
        writer.container(node.child(3), styles.diff_half_header, |writer| {
            writer.text_styled(
                node.child(3).child(1),
                context.styles.text.muted,
                &diff.right_header,
            );
        });
    });
}

fn emit_side_by_side(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    start: usize,
    window: usize,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    for (local_idx, row) in diff.rows.iter().skip(start).take(window).enumerate() {
        let node = parent.child(row.id().raw());
        match row {
            DiffViewRow::UnchangedFold {
                fold_id,
                line_count,
                expanded,
                ..
            } => emit_fold_bar(writer, context, node, *fold_id, *line_count, *expanded),
            DiffViewRow::Content {
                row: content,
                whitespace_ignored,
                ..
            } => {
                let (left, right, left_bg, right_bg) =
                    split_row_panes(styles, content, *whitespace_ignored);
                let divider_style = connector_style_for_row(styles, &diff.connectors, local_idx);
                writer.container(node, styles.diff_row, |writer| {
                    emit_pane(
                        writer,
                        context,
                        node.child(1),
                        &diff.path,
                        left,
                        left_bg,
                        MAX_SIDE_BY_SIDE_CHARS,
                    );
                    writer.begin_container(node.child(2), divider_style);
                    writer.end();
                    emit_pane(
                        writer,
                        context,
                        node.child(3),
                        &diff.path,
                        right,
                        right_bg,
                        MAX_SIDE_BY_SIDE_CHARS,
                    );
                });
            }
        }
    }
}

fn emit_top_bottom(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    start: usize,
    half: usize,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let top_node = parent.child(10);
    writer.container(top_node, styles.diff_scroll, |writer| {
        writer.container(top_node.child(1), styles.diff_fold_bar, |writer| {
            writer.text_styled(
                top_node.child(1).child(1),
                context.styles.text.muted,
                &diff.left_header,
            );
        });
        for row in diff.rows.iter().skip(start).take(half) {
            emit_single_side_row(writer, context, top_node.child(2), &diff.path, row, true);
        }
    });
    if diff.connectors.is_empty() {
        writer.begin_container(parent.child(11), styles.diff_divider_h);
        writer.end();
    } else {
        let strip = parent.child(11);
        writer.container(strip, styles.diff_connector_bar, |writer| {
            for (idx, band) in diff.connectors.iter().enumerate() {
                let seg_style = connector_kind_style(styles, band.kind);
                writer.begin_container(strip.child(idx as u64 + 1), seg_style);
                writer.end();
            }
        });
    }
    let bot_node = parent.child(12);
    writer.container(bot_node, styles.diff_scroll, |writer| {
        writer.container(bot_node.child(1), styles.diff_fold_bar, |writer| {
            writer.text_styled(
                bot_node.child(1).child(1),
                context.styles.text.muted,
                &diff.right_header,
            );
        });
        for row in diff.rows.iter().skip(start).take(half) {
            emit_single_side_row(writer, context, bot_node.child(2), &diff.path, row, false);
        }
    });
}

fn emit_single_side_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    path: &str,
    row: &DiffViewRow,
    left_side: bool,
) {
    let styles = &context.styles.shell.git_diff;
    let node = parent.child(row.id().raw());
    match row {
        DiffViewRow::UnchangedFold {
            fold_id,
            line_count,
            expanded,
            ..
        } => emit_fold_bar(writer, context, node, *fold_id, *line_count, *expanded),
        DiffViewRow::Content {
            row: content,
            whitespace_ignored,
            ..
        } => {
            let (left, right, left_bg, right_bg) =
                split_row_panes(styles, content, *whitespace_ignored);
            if left_side {
                emit_pane(
                    writer,
                    context,
                    node,
                    path,
                    left,
                    left_bg,
                    MAX_SINGLE_PANE_CHARS,
                );
            } else {
                emit_pane(
                    writer,
                    context,
                    node,
                    path,
                    right,
                    right_bg,
                    MAX_SINGLE_PANE_CHARS,
                );
            }
        }
    }
}

pub(super) fn emit_fold_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    fold_id: u64,
    line_count: u64,
    expanded: bool,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(node, styles.diff_fold_bar);
    writer.on_click(context.routes.diff_toggle_fold.bind(fold_id));
    let icon = if expanded {
        IconId::ChevronDown
    } else {
        IconId::ChevronRight
    };
    writer.icon(node.child(1), icon, context.styles.text.muted);
    let label = format!("{line_count} 行未更改");
    writer.text_styled(node.child(2), context.styles.text.muted, &label);
    writer.end();
}

type PaneCell<'a> = Option<(&'a DiffLine, u64)>;

fn emit_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
    cell: PaneCell<'_>,
    bg_style: StyleId,
    max_chars: usize,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, bg_style, |writer| {
        writer.container(node.child(1), styles.diff_gutter, |writer| {
            let number = cell.map_or_else(String::new, |(_, line_no)| line_no.to_string());
            writer.text_styled(
                node.child(1).child(1),
                context.styles.text.gutter_dim,
                &number,
            );
        });
        writer.container(node.child(2), styles.diff_pane, |writer| {
            let text = cell.map_or("", |(item, _)| item.text());
            let clipped = truncate_line(text, max_chars);
            highlight::emit_highlighted_code(
                writer,
                node.child(2).child(1),
                path,
                &clipped,
                &context.styles.syntax,
            );
        });
    });
}

/// Maps diff rows onto equal-width 50/50 `diff_half_pane_*` styles (`grow_min_zero`).
fn split_row_panes<'a>(
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
    row: &'a DiffRow,
    whitespace_ignored: bool,
) -> (PaneCell<'a>, PaneCell<'a>, StyleId, StyleId) {
    match row {
        DiffRow::Equal(line) => (
            Some((line, line.line_number())),
            Some((line, line.new_line_number())),
            styles.diff_half_pane,
            styles.diff_half_pane,
        ),
        DiffRow::Added(line) => {
            let bg = if whitespace_ignored {
                styles.diff_half_pane
            } else {
                styles.diff_half_pane_add
            };
            (
                None,
                Some((line, line.line_number())),
                styles.diff_half_pane_gap,
                bg,
            )
        }
        DiffRow::Removed(line) => {
            let bg = if whitespace_ignored {
                styles.diff_half_pane
            } else {
                styles.diff_half_pane_del
            };
            (
                Some((line, line.line_number())),
                None,
                bg,
                styles.diff_half_pane_gap,
            )
        }
        DiffRow::Modified { old, new, .. } => {
            let bg = if whitespace_ignored {
                styles.diff_half_pane
            } else {
                styles.diff_half_pane_mod
            };
            (
                Some((old, old.line_number())),
                Some((new, new.line_number())),
                bg,
                bg,
            )
        }
        DiffRow::Gap => (
            None,
            None,
            styles.diff_half_pane_gap,
            styles.diff_half_pane_gap,
        ),
    }
}

/// Maps viewport-relative connector band coordinates onto each side-by-side divider row.
fn connector_style_for_row(
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
    connectors: &[kode_git::DiffConnectorBand],
    local_row_index: usize,
) -> StyleId {
    let top = local_row_index as f64 * GitLogController::DIFF_ROW_HEIGHT_PX;
    let bottom = top + GitLogController::DIFF_ROW_HEIGHT_PX;
    connectors
        .iter()
        .find(|band| band.left_top < bottom && band.left_bottom > top)
        .map_or(styles.diff_divider_v, |band| {
            connector_kind_style(styles, band.kind)
        })
}

const fn connector_kind_style(
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
    kind: ConnectorKind,
) -> StyleId {
    match kind {
        ConnectorKind::Added => styles.diff_connector_add,
        ConnectorKind::Removed => styles.diff_connector_del,
        ConnectorKind::Modified => styles.diff_connector_mod,
    }
}
