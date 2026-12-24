// @author kongweiguang

//! Bounded Side-by-Side (1:1), Top-Bottom, and Unified row emission with expandable folds.

use kode_git::{DiffLine, DiffRow, DiffViewLayout, DiffViewRow};
use kpui::prelude::{IconId, NodeKey, SlotWriter, StyleId};

use super::super::common::RenderContext;
use crate::workbench_app::controller::DiffViewData;

const MAX_RENDERED_DIFF_ROWS: usize = 200;

/// Dispatches row emission for the active layout while preserving snapshot-stable `DiffRowId` keys.
pub(super) fn emit_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(parent, styles.diff_scroll, |writer| {
        if diff.rows.is_empty() {
            writer.text_static(
                parent.child(1),
                context.styles.text.dim,
                "No differences found.",
            );
            return;
        }
        match diff.layout {
            DiffViewLayout::SideBySide => emit_side_by_side(writer, context, diff, parent),
            DiffViewLayout::TopBottom => emit_top_bottom(writer, context, diff, parent),
            DiffViewLayout::Unified => emit_unified(writer, context, diff, parent),
        }
    });
}

fn emit_side_by_side(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    for row in diff.rows.iter().take(MAX_RENDERED_DIFF_ROWS) {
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
                writer.container(node, styles.diff_row, |writer| {
                    emit_pane(writer, context, node.child(1), left, left_bg);
                    writer.begin_container(node.child(2), styles.diff_divider_v);
                    writer.end();
                    emit_pane(writer, context, node.child(3), right, right_bg);
                });
            }
        }
    }
}

fn emit_top_bottom(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    let half = MAX_RENDERED_DIFF_ROWS / 2;
    let top_node = parent.child(10);
    writer.container(top_node, styles.diff_scroll, |writer| {
        writer.container(top_node.child(1), styles.diff_fold_bar, |writer| {
            writer.text_styled(
                top_node.child(1).child(1),
                context.styles.text.muted,
                diff.left_badge,
            );
        });
        for row in diff.rows.iter().take(half) {
            emit_single_side_row(writer, context, top_node.child(2), row, true);
        }
    });
    writer.begin_container(parent.child(11), styles.diff_divider_h);
    writer.end();
    let bot_node = parent.child(12);
    writer.container(bot_node, styles.diff_scroll, |writer| {
        writer.container(bot_node.child(1), styles.diff_fold_bar, |writer| {
            writer.text_styled(
                bot_node.child(1).child(1),
                context.styles.text.muted,
                diff.right_badge,
            );
        });
        for row in diff.rows.iter().take(half) {
            emit_single_side_row(writer, context, bot_node.child(2), row, false);
        }
    });
}

fn emit_unified(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    parent: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    for row in diff.rows.iter().take(MAX_RENDERED_DIFF_ROWS) {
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
                    emit_unified_line(writer, context, node, " ", line, styles.diff_row);
                }
                DiffRow::Added(line) => {
                    let bg = if *whitespace_ignored {
                        styles.diff_row
                    } else {
                        styles.diff_row_add
                    };
                    emit_unified_line(writer, context, node, "+", line, bg);
                }
                DiffRow::Removed(line) => {
                    let bg = if *whitespace_ignored {
                        styles.diff_row
                    } else {
                        styles.diff_row_del
                    };
                    emit_unified_line(writer, context, node, "-", line, bg);
                }
                DiffRow::Modified { old, new, .. } => {
                    let (del_bg, add_bg) = if *whitespace_ignored {
                        (styles.diff_row, styles.diff_row)
                    } else {
                        (styles.diff_row_del, styles.diff_row_add)
                    };
                    emit_unified_line(writer, context, node.child(1), "-", old, del_bg);
                    emit_unified_line(writer, context, node.child(2), "+", new, add_bg);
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
                emit_pane(writer, context, node, left, left_bg);
            } else {
                emit_pane(writer, context, node, right, right_bg);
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

fn emit_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    line: Option<&DiffLine>,
    bg_style: StyleId,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, bg_style, |writer| {
        writer.container(node.child(1), styles.diff_gutter, |writer| {
            let number = line.map_or_else(String::new, |item| item.line_number().to_string());
            writer.text_styled(
                node.child(1).child(1),
                context.styles.text.gutter_dim,
                &number,
            );
        });
        writer.container(node.child(2), styles.diff_pane, |writer| {
            let text = line.map_or("", DiffLine::text);
            writer.text_styled(node.child(2).child(1), context.styles.syntax.body, text);
        });
    });
}

fn emit_unified_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    marker: &str,
    line: &DiffLine,
    bg_style: StyleId,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, bg_style, |writer| {
        writer.container(node.child(1), styles.diff_gutter, |writer| {
            let num = line.line_number().to_string();
            writer.text_styled(node.child(1).child(1), context.styles.text.gutter_dim, &num);
        });
        let marker_style = match marker {
            "+" => context.styles.text.git_a,
            "-" => context.styles.text.git_d,
            _ => context.styles.text.dim,
        };
        writer.text_styled(node.child(2), marker_style, marker);
        writer.container(node.child(3), styles.diff_pane, |writer| {
            writer.text_styled(
                node.child(3).child(1),
                context.styles.syntax.body,
                line.text(),
            );
        });
    });
}

fn split_row_panes<'a>(
    styles: &crate::workbench_app::chrome::layout::GitDiffStyles,
    row: &'a DiffRow,
    whitespace_ignored: bool,
) -> (Option<&'a DiffLine>, Option<&'a DiffLine>, StyleId, StyleId) {
    match row {
        DiffRow::Equal(line) => (Some(line), Some(line), styles.diff_row, styles.diff_row),
        DiffRow::Added(line) => {
            let bg = if whitespace_ignored {
                styles.diff_row
            } else {
                styles.diff_row_add
            };
            (None, Some(line), styles.diff_row_gap, bg)
        }
        DiffRow::Removed(line) => {
            let bg = if whitespace_ignored {
                styles.diff_row
            } else {
                styles.diff_row_del
            };
            (Some(line), None, bg, styles.diff_row_gap)
        }
        DiffRow::Modified { old, new, .. } => {
            let bg = if whitespace_ignored {
                styles.diff_row
            } else {
                styles.diff_row_mod
            };
            (Some(old), Some(new), bg, bg)
        }
        DiffRow::Gap => (None, None, styles.diff_row_gap, styles.diff_row_gap),
    }
}
