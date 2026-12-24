// @author kongweiguang

//! Bounded Side-by-Side (1:1), Top-Bottom, and Unified row emission with expandable folds.

use kode_git::{ConnectorKind, DiffLine, DiffRow, DiffViewLayout, DiffViewRow};
use kpui::prelude::{IconId, NodeKey, SlotWriter, StyleId};

use super::super::common::{RenderContext, g3_action};
use crate::workbench_app::controller::{DiffViewData, GitLogController};
use crate::workbench_app::messages::G3Command;

const DIFF_ROW_HEIGHT_PX: f64 = 20.0;
const MAX_SIDE_BY_SIDE_CHARS: usize = 54;
const MAX_SINGLE_PANE_CHARS: usize = 108;

/// Dispatches viewport-windowed row emission while preserving snapshot-stable `DiffRowId` keys.
pub(super) fn emit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let window = GitLogController::diff_page_size(diff.layout);
    let start = diff.scroll_row.min(diff.rows.len().saturating_sub(1));
    writer.container(parent, styles.diff_scroll, |writer| {
        if diff.rows.is_empty() {
            writer.text_static(
                parent.child(1),
                context.styles.text.dim,
                "No differences found.",
            );
            return;
        }
        let body = parent.child(20);
        writer.container(body, styles.diff_scroll, |writer| match diff.layout {
            DiffViewLayout::SideBySide => {
                emit_side_by_side(writer, context, diff, start, window, body);
            }
            DiffViewLayout::TopBottom => {
                emit_top_bottom(writer, context, diff, start, window, body);
            }
            DiffViewLayout::Unified => emit_unified(writer, context, diff, start, window, body),
        });
        if start > 0 || start + window < diff.total_rows || !diff.connectors.is_empty() {
            emit_scroll_footer(writer, context, diff, start, window, parent.child(21));
        }
    });
}

fn emit_scroll_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    start: usize,
    window: usize,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let end = (start + window).min(diff.total_rows);
    writer.container(node, styles.diff_fold_bar, |writer| {
        if start > 0 {
            let prev = node.child(1);
            writer.begin_container(prev, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::DiffPageUp));
            writer.text_static(prev.child(1), context.styles.text.accent, "Prev Rows");
            writer.end();
        }
        let summary = format!(
            "Rows {}-{}/{} ({} bands, {} anchors)",
            start + 1,
            end,
            diff.total_rows,
            diff.connectors.len(),
            diff.scroll_anchors.len()
        );
        writer.text_styled(node.child(2), context.styles.text.dim, &summary);
        if end < diff.total_rows {
            let next = node.child(3);
            writer.begin_container(next, styles.diff_badge);
            writer.on_click(g3_action(context, G3Command::DiffPageDown));
            writer.text_static(next.child(1), context.styles.text.accent, "Next Rows");
            writer.end();
        }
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
                diff.left_badge,
            );
        });
        for row in diff.rows.iter().skip(start).take(half) {
            emit_single_side_row(writer, context, top_node.child(2), row, true);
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
                diff.right_badge,
            );
        });
        for row in diff.rows.iter().skip(start).take(half) {
            emit_single_side_row(writer, context, bot_node.child(2), row, false);
        }
    });
}

fn emit_unified(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    start: usize,
    window: usize,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    for row in diff.rows.iter().skip(start).take(window) {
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
            } => match content {
                DiffRow::Equal(line) => {
                    emit_unified_line(
                        writer,
                        context,
                        node,
                        " ",
                        line.new_line_number(),
                        line,
                        styles.diff_row,
                    );
                }
                DiffRow::Added(line) => {
                    let bg = if *whitespace_ignored {
                        styles.diff_row
                    } else {
                        styles.diff_row_add
                    };
                    emit_unified_line(writer, context, node, "+", line.line_number(), line, bg);
                }
                DiffRow::Removed(line) => {
                    let bg = if *whitespace_ignored {
                        styles.diff_row
                    } else {
                        styles.diff_row_del
                    };
                    emit_unified_line(writer, context, node, "-", line.line_number(), line, bg);
                }
                DiffRow::Modified { old, new, .. } => {
                    let (del_bg, add_bg) = if *whitespace_ignored {
                        (styles.diff_row, styles.diff_row)
                    } else {
                        (styles.diff_row_del, styles.diff_row_add)
                    };
                    emit_unified_line(
                        writer,
                        context,
                        node.child(1),
                        "-",
                        old.line_number(),
                        old,
                        del_bg,
                    );
                    emit_unified_line(
                        writer,
                        context,
                        node.child(2),
                        "+",
                        new.line_number(),
                        new,
                        add_bg,
                    );
                }
                DiffRow::Gap => {}
            },
        }
    }
}

fn emit_single_side_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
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
                emit_pane(writer, context, node, left, left_bg, MAX_SINGLE_PANE_CHARS);
            } else {
                emit_pane(
                    writer,
                    context,
                    node,
                    right,
                    right_bg,
                    MAX_SINGLE_PANE_CHARS,
                );
            }
        }
    }
}

fn emit_fold_bar(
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
            writer.text_styled(node.child(2).child(1), context.styles.syntax.body, &clipped);
        });
    });
}

fn emit_unified_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    marker: &str,
    line_number: u64,
    line: &DiffLine,
    bg_style: StyleId,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, bg_style, |writer| {
        writer.container(node.child(1), styles.diff_gutter, |writer| {
            let num = line_number.to_string();
            writer.text_styled(node.child(1).child(1), context.styles.text.gutter_dim, &num);
        });
        let marker_style = match marker {
            "+" => context.styles.text.git_a,
            "-" => context.styles.text.git_d,
            _ => context.styles.text.dim,
        };
        writer.text_styled(node.child(2), marker_style, marker);
        writer.container(node.child(3), styles.diff_pane, |writer| {
            let clipped = truncate_line(line.text(), MAX_SINGLE_PANE_CHARS);
            writer.text_styled(node.child(3).child(1), context.styles.syntax.body, &clipped);
        });
    });
}

fn truncate_line(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars.saturating_sub(1)).collect();
    if chars.next().is_none() || (max_chars > 0 && chars.next().is_none()) {
        return text.to_owned();
    }
    format!("{prefix}…")
}

fn split_row_panes<'a>(
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
    row: &'a DiffRow,
    whitespace_ignored: bool,
) -> (PaneCell<'a>, PaneCell<'a>, StyleId, StyleId) {
    match row {
        DiffRow::Equal(line) => (
            Some((line, line.line_number())),
            Some((line, line.new_line_number())),
            styles.diff_row,
            styles.diff_row,
        ),
        DiffRow::Added(line) => {
            let bg = if whitespace_ignored {
                styles.diff_row
            } else {
                styles.diff_row_add
            };
            (
                None,
                Some((line, line.line_number())),
                styles.diff_row_gap,
                bg,
            )
        }
        DiffRow::Removed(line) => {
            let bg = if whitespace_ignored {
                styles.diff_row
            } else {
                styles.diff_row_del
            };
            (
                Some((line, line.line_number())),
                None,
                bg,
                styles.diff_row_gap,
            )
        }
        DiffRow::Modified { old, new, .. } => {
            let bg = if whitespace_ignored {
                styles.diff_row
            } else {
                styles.diff_row_mod
            };
            (
                Some((old, old.line_number())),
                Some((new, new.line_number())),
                bg,
                bg,
            )
        }
        DiffRow::Gap => (None, None, styles.diff_row_gap, styles.diff_row_gap),
    }
}

/// Maps viewport-relative connector band coordinates onto each side-by-side divider row.
fn connector_style_for_row(
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
    connectors: &[kode_git::DiffConnectorBand],
    local_row_index: usize,
) -> StyleId {
    let top = local_row_index as f64 * DIFF_ROW_HEIGHT_PX;
    let bottom = top + DIFF_ROW_HEIGHT_PX;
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

#[cfg(test)]
mod tests {
    use super::truncate_line;

    #[test]
    fn truncate_line_preserves_exact_boundary_and_truncates_overflow() {
        let exact = "a".repeat(54);
        assert_eq!(truncate_line(&exact, 54), exact);
        assert_eq!(truncate_line(&"b".repeat(53), 54).len(), 53);
        let over = truncate_line(&"c".repeat(55), 54);
        assert!(over.ends_with('…') && over.chars().count() == 54);
        assert_eq!(truncate_line("", 0), "");
        assert_eq!(truncate_line("x", 0), "…");
        assert_eq!(truncate_line("x", 1), "x");
        assert_eq!(truncate_line("xy", 1), "…");
        assert_eq!(truncate_line("你好世界", 4), "你好世界");
        assert_eq!(truncate_line("你好世界啊", 4), "你好世…");
    }
}
