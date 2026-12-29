// @author kongweiguang
#![deny(unsafe_code)]

//! Pane emission, intraline highlight dispatch, and divider connector mapping for Diff rows.

use std::borrow::Cow;

use kode_git::{ConnectorKind, DiffLine, DiffRow};
use kpui::prelude::{NodeKey, SlotWriter, StyleId, TextHighlight};

use super::super::common::RenderContext;
use super::highlight;
use super::viewport::{LineSlice, clip_highlights_to_slice, compute_line_intraline_highlights};
use crate::workbench_app::chrome::layout::GitDiffStyles;
use crate::workbench_app::controller::GitLogController;

pub(super) const EMPTY_SLICE: LineSlice<'static> = LineSlice {
    text: "",
    byte_start: 0,
    byte_end: 0,
};

pub(super) type PaneCell<'a> = Option<(&'a DiffLine, u64)>;

pub(super) struct PaneEmit<'a> {
    pub(super) cell: PaneCell<'a>,
    pub(super) display: Cow<'a, str>,
    pub(super) slice: LineSlice<'a>,
    pub(super) bg_style: StyleId,
    pub(super) highlights: &'a [TextHighlight],
    pub(super) show_number: bool,
    pub(super) select_line: Option<kode_git::StageLine>,
    pub(super) selected: bool,
}

/// Derives a collision-free child key for wrapped continuation rows inside one logical diff row.
pub(super) const fn wrapped_row_key(base_id: u64, seg_idx: usize) -> u64 {
    if seg_idx == 0 {
        base_id
    } else {
        base_id ^ ((seg_idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }
}

pub(super) fn cell_text<'a>(cell: PaneCell<'a>) -> &'a str {
    cell.map_or("", |(line, _)| line.text())
}

#[allow(
    clippy::too_many_arguments,
    reason = "Renders one aligned left/right visual row sharing a single divider style"
)]
pub(super) fn emit_sbs_visual_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
    divider_style: StyleId,
    left: PaneEmit<'_>,
    right: PaneEmit<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(node, styles.diff_row, |writer| {
        emit_pane(writer, context, node.child(1), path, left);
        if divider_style != styles.diff_divider_v {
            let color = if divider_style == styles.diff_connector_add {
                context.shell.theme.colors().git_a
            } else if divider_style == styles.diff_connector_del {
                context.shell.theme.colors().git_d
            } else {
                context.shell.theme.colors().git_m
            };
            super::ribbons::emit_connector_ribbon(
                writer,
                node.child(2),
                divider_style,
                color,
                GitLogController::DIFF_ROW_HEIGHT_PX as f32,
            );
        } else {
            writer.begin_container(node.child(2), divider_style);
            writer.end();
        }
        emit_pane(writer, context, node.child(3), path, right);
    });
}

pub(super) fn emit_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
    item: PaneEmit<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    let clipped_hl = clip_highlights_to_slice(&item.slice, item.highlights);
    writer.container(node, item.bg_style, |writer| {
        writer.begin_container(node.child(1), styles.diff_gutter);
        let number = if item.show_number {
            item.cell
                .map_or_else(String::new, |(_, line_no)| line_no.to_string())
        } else {
            String::new()
        };
        if item.show_number
            && let Some(line) = item.select_line
        {
            use crate::workbench_app::emit::project::commit::actions::{
                CommitE2Msg, dd14_actions::encode_stage_line,
            };
            let raw = encode_stage_line(line, false);
            writer.on_click(context.routes.commit_e2.bind(CommitE2Msg::DiffToggleLine(raw).encode()));
            let glyph = if item.selected { "☑" } else { "☐" };
            let glyph_style = if item.selected {
                context.styles.text.accent
            } else {
                context.styles.text.gutter_dim
            };
            writer.text_static(node.child(1).child(2), glyph_style, glyph);
        }
        writer.text_styled(
            node.child(1).child(1),
            context.styles.text.gutter_dim,
            &number,
        );
        writer.end();
        writer.container(node.child(2), styles.diff_pane, |writer| {
            highlight::emit_highlighted_code_with_highlights(
                writer,
                node.child(2).child(1),
                path,
                &item.display,
                item.slice.text,
                &context.styles.syntax,
                &clipped_hl,
            );
        });
    });
}

/// Computes intraline background highlights for `Modified` rows when whitespace is active.
pub(super) fn row_intraline_highlights(
    styles: &GitDiffStyles,
    row: &DiffRow,
    whitespace_ignored: bool,
) -> (Vec<TextHighlight>, Vec<TextHighlight>) {
    if whitespace_ignored {
        return (Vec::new(), Vec::new());
    }
    let DiffRow::Modified { old, new, .. } = row else {
        return (Vec::new(), Vec::new());
    };
    compute_line_intraline_highlights(
        old.text(),
        new.text(),
        styles.diff_intraline_del_bg,
        styles.diff_intraline_add_bg,
    )
}

/// Maps diff rows onto equal-width 50/50 `diff_half_pane_*` styles (`grow_min_zero`).
pub(super) fn split_row_panes<'a>(
    styles: &GitDiffStyles,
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
pub(super) fn connector_style_for_row(
    styles: &GitDiffStyles,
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

pub(super) const fn connector_kind_style(styles: &GitDiffStyles, kind: ConnectorKind) -> StyleId {
    match kind {
        ConnectorKind::Added => styles.diff_connector_add,
        ConnectorKind::Removed => styles.diff_connector_del,
        ConnectorKind::Modified => styles.diff_connector_mod,
    }
}
