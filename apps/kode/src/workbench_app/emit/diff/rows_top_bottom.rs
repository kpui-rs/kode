// @author kongweiguang
#![deny(unsafe_code)]

//! Top-Bottom stacked diff emission with synchronized visual-row scrolling and connector strip.

use std::borrow::Cow;

use kode_git::diff_engine::MovedLineMask;
use kode_git::{DiffRow, DiffViewRow};
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::RenderContext;
use super::super::panes::{
    PaneEmit, cell_text, connector_kind_style, emit_pane, row_intraline_highlights,
    split_row_panes, wrapped_row_key,
};
use super::super::viewport::{format_clipped_display, wrap_line_segments};
use super::{MAX_SINGLE_PANE_CHARS, StreamViewport, emit_fold_bar, rows_wrap};
use crate::workbench_app::controller::DiffViewData;

#[derive(Clone, Copy)]
enum DiffPaneSide {
    Left,
    Right,
}

#[derive(Clone, Copy)]
struct SingleRowFlags {
    whitespace_ignored: bool,
    is_moved: bool,
}

/// Emits top (old) and bottom (new) diff panes separated by the horizontal connector strip.
pub(super) fn emit_top_bottom(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    moved: &MovedLineMask,
    stream: StreamViewport,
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
        emit_single_side_stream(
            writer,
            context,
            top_node.child(2),
            diff,
            moved,
            stream,
            DiffPaneSide::Left,
        );
    });
    emit_connector_strip(writer, context, diff, parent.child(11));
    let bot_node = parent.child(12);
    writer.container(bot_node, styles.diff_scroll, |writer| {
        writer.container(bot_node.child(1), styles.diff_fold_bar, |writer| {
            writer.text_styled(
                bot_node.child(1).child(1),
                context.styles.text.muted,
                &diff.right_header,
            );
        });
        emit_single_side_stream(
            writer,
            context,
            bot_node.child(2),
            diff,
            moved,
            stream,
            DiffPaneSide::Right,
        );
    });
}

fn emit_connector_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    node: NodeKey,
) {
    let styles = &context.styles.shell.git_diff;
    if diff.connectors.is_empty() {
        writer.begin_container(node, styles.diff_divider_h);
        writer.end();
        return;
    }
    writer.container(node, styles.diff_connector_bar, |writer| {
        for (idx, band) in diff.connectors.iter().enumerate() {
            writer.begin_container(
                node.child(idx as u64 + 1),
                connector_kind_style(styles, band.kind),
            );
            writer.end();
        }
    });
}

fn emit_single_side_stream(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    diff: &DiffViewData,
    moved: &MovedLineMask,
    stream: StreamViewport,
    side: DiffPaneSide,
) {
    let wrap_side = match side {
        DiffPaneSide::Left => rows_wrap::WrapPaneSide::Left,
        DiffPaneSide::Right => rows_wrap::WrapPaneSide::Right,
    };
    let window = rows_wrap::visible_visual_window(&diff.rows, stream.start, stream.limit, |r| {
        rows_wrap::single_side_visual_span(r, stream.word_wrap, MAX_SINGLE_PANE_CHARS, wrap_side)
    });
    let mut emitted = 0_usize;
    for (row_idx, seg_skip) in window {
        if emitted >= stream.limit {
            break;
        }
        let row = &diff.rows[row_idx];
        let base_id = row.id().raw();
        let is_moved = match side {
            DiffPaneSide::Left => moved.is_removed_moved(row_idx),
            DiffPaneSide::Right => moved.is_added_moved(row_idx),
        };
        emitted += match row {
            DiffViewRow::UnchangedFold {
                fold_id,
                line_count,
                expanded,
                ..
            } => {
                emit_fold_bar(
                    writer,
                    context,
                    parent.child(base_id),
                    *fold_id,
                    *line_count,
                    *expanded,
                );
                1
            }
            DiffViewRow::Content {
                row: content,
                whitespace_ignored,
                ..
            } => emit_single_content_row(
                writer,
                context,
                parent,
                base_id,
                diff,
                content,
                SingleRowFlags {
                    whitespace_ignored: *whitespace_ignored,
                    is_moved,
                },
                stream,
                side,
                seg_skip,
                stream.limit.saturating_sub(emitted),
            ),
        };
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Passes row payload and wrap budget directly without allocating a wrapper"
)]
fn emit_single_content_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    base_id: u64,
    diff: &DiffViewData,
    content: &DiffRow,
    flags: SingleRowFlags,
    stream: StreamViewport,
    side: DiffPaneSide,
    seg_skip: usize,
    remaining: usize,
) -> usize {
    let path = &diff.path;
    let styles = &context.styles.shell.git_diff;
    let (left, right, left_bg, right_bg) =
        split_row_panes(styles, content, flags.whitespace_ignored);
    let (left_hl, right_hl) = row_intraline_highlights(styles, content, flags.whitespace_ignored);
    let is_moved = flags.is_moved;
    let (cell, bg_style, highlights) = match side {
        DiffPaneSide::Left => (left, left_bg, left_hl),
        DiffPaneSide::Right => (right, right_bg, right_hl),
    };
    let show_checkbox_col = diff.can_stage_lines || diff.can_unstage_lines || diff.can_revert_lines;
    let select_line = if show_checkbox_col {
        match (side, content) {
            (DiffPaneSide::Left, DiffRow::Removed(l)) => Some(kode_git::StageLine::Old(l.line_number().saturating_sub(1) as usize)),
            (DiffPaneSide::Left, DiffRow::Modified { old, .. }) => Some(kode_git::StageLine::Old(old.line_number().saturating_sub(1) as usize)),
            (DiffPaneSide::Right, DiffRow::Added(l)) => Some(kode_git::StageLine::New(l.line_number().saturating_sub(1) as usize)),
            (DiffPaneSide::Right, DiffRow::Modified { new, .. }) => Some(kode_git::StageLine::New(new.line_number().saturating_sub(1) as usize)),
            _ => None,
        }
    } else {
        None
    };
    let selected = select_line.is_some_and(|l| diff.selected_lines.contains(&l));
    if !stream.word_wrap {
        let (display, slice) =
            format_clipped_display(cell_text(cell), stream.scroll_col, MAX_SINGLE_PANE_CHARS);
        emit_pane(
            writer,
            context,
            parent.child(base_id),
            path,
            PaneEmit {
                cell,
                display,
                slice,
                bg_style,
                highlights: &highlights,
                show_number: true,
                show_checkbox_col,
                select_line,
                selected,
                is_moved,
            },
        );
        return 1;
    }
    let mut count = 0_usize;
    for (seg_idx, slice) in wrap_line_segments(cell_text(cell), MAX_SINGLE_PANE_CHARS)
        .into_iter()
        .enumerate()
        .skip(seg_skip)
    {
        if count >= remaining {
            break;
        }
        emit_pane(
            writer,
            context,
            parent.child(wrapped_row_key(base_id, seg_idx)),
            path,
            PaneEmit {
                cell,
                display: Cow::Borrowed(slice.text),
                slice,
                bg_style,
                highlights: &highlights,
                show_number: seg_idx == 0,
                show_checkbox_col,
                select_line,
                selected,
                is_moved,
            },
        );
        count += 1;
    }
    count
}
