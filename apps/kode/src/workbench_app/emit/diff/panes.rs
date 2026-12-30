// @author kongweiguang
#![deny(unsafe_code)]

//! Pane emission, intraline highlight dispatch, and divider connector mapping for Diff rows.

use std::borrow::Cow;

use kode_git::diff_engine::MovedLineMask;
use kode_git::{ConnectorKind, DiffLine, DiffRow};
use kpui::prelude::{NodeKey, SlotWriter, StyleId, TextHighlight};

use super::super::common::RenderContext;
use super::center_gutter::{CenterGutterRow, LineCheckboxSpec, emit_dual_ln_center_gutter};
use super::gutter_widgets::emit_checkbox_slot;
use super::highlight;
use super::ribbons::HunkGutterActions;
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
    pub(super) show_checkbox_col: bool,
    pub(super) select_line: Option<kode_git::StageLine>,
    pub(super) selected: bool,
    pub(super) is_moved: bool,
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
    reason = "Renders one aligned left/right visual row sharing a 108px dual-line-number center gutter"
)]
pub(super) fn emit_sbs_visual_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
    band: Option<(ConnectorKind, usize, usize)>,
    hunk_actions: HunkGutterActions,
    left: PaneEmit<'_>,
    right: PaneEmit<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    let show_numbers = left.show_number || right.show_number;
    let left_line_no = left.cell.map(|(_, line_no)| line_no);
    let right_line_no = right.cell.map(|(_, line_no)| line_no);
    let line_checkbox = build_sbs_line_checkbox(context, &left, &right);
    let cb_label = line_checkbox.as_ref().map(|(_, _, label)| label.as_str()).unwrap_or("");
    let gutter_item = CenterGutterRow {
        row_height_px: GitLogController::DIFF_ROW_HEIGHT_PX as f32,
        band,
        actions: hunk_actions,
        left_line_no,
        right_line_no,
        show_numbers,
        line_checkbox: line_checkbox.as_ref().map(|(checked, action, _)| LineCheckboxSpec {
            checked: *checked,
            action: *action,
            a11y_label: cb_label,
        }),
    };
    writer.container(node, styles.diff_row, |writer| {
        emit_sbs_code_pane(writer, context, node.child(1), path, &left);
        emit_dual_ln_center_gutter(writer, context, node.child(2), gutter_item);
        emit_sbs_code_pane(writer, context, node.child(3), path, &right);
    });
}

fn build_sbs_line_checkbox(
    context: &RenderContext<'_>,
    left: &PaneEmit<'_>,
    right: &PaneEmit<'_>,
) -> Option<(bool, Option<kpui::prelude::BoundAction>, String)> {
    if !(left.show_checkbox_col || right.show_checkbox_col) {
        return None;
    }
    let checked = left.selected || right.selected;
    let line_target = right.select_line.or(left.select_line);
    let action = if left.show_number || right.show_number {
        line_target.map(|line| {
            use crate::workbench_app::emit::project::commit::actions::{
                CommitE2Msg, dd14_actions::encode_stage_line,
            };
            let raw = encode_stage_line(line, false);
            context
                .routes
                .commit_e2
                .bind(CommitE2Msg::DiffToggleLine(raw).encode())
        })
    } else {
        None
    };
    let label = right
        .cell
        .or(left.cell)
        .map_or_else(String::new, |(_, line_no)| format!("line {line_no}"));
    Some((checked, action, label))
}

fn emit_sbs_code_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
    item: &PaneEmit<'_>,
) {
    let styles = &context.styles.shell.git_diff;
    let clipped_hl = clip_highlights_to_slice(&item.slice, item.highlights);
    writer.container(node, item.bg_style, |writer| {
        if item.is_moved {
            emit_moved_accent_strip(writer, context, node.child(3));
        }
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

/// Emits a non-shifting `3px` soft violet accent bar + subtle tint marking a relocated row.
pub(super) fn emit_moved_accent_strip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let row_h = GitLogController::DIFF_ROW_HEIGHT_PX as f32;
    let cmds = super::overview_marks::moved_marker_commands(row_h, context.shell.theme.colors());
    writer.canvas(node, context.styles.shell.git_diff.diff_gutter, cmds);
    kpui::kit::LocalOffset::apply_box(writer, 0.0, 0.0, 9.0, row_h);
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
        if item.is_moved {
            emit_moved_accent_strip(writer, context, node.child(4));
        }
        if item.show_checkbox_col {
            let toggle_action = if item.show_number {
                item.select_line.map(|line| {
                    use crate::workbench_app::emit::project::commit::actions::{
                        CommitE2Msg, dd14_actions::encode_stage_line,
                    };
                    let raw = encode_stage_line(line, false);
                    context.routes.commit_e2.bind(CommitE2Msg::DiffToggleLine(raw).encode())
                })
            } else {
                None
            };
            let label = item
                .cell
                .map_or_else(String::new, |(_, line_no)| format!("line {line_no}"));
            emit_checkbox_slot(
                writer,
                context,
                node.child(3),
                item.selected,
                toggle_action,
                &label,
            );
        }
        writer.begin_container(node.child(1), styles.diff_gutter);
        let number = if item.show_number {
            item.cell
                .map_or_else(String::new, |(_, line_no)| line_no.to_string())
        } else {
            String::new()
        };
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
                styles.diff_half_pane,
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
                styles.diff_half_pane,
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

/// Returns the connector kind for a single content diff row when whitespace is active.
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "Internal row classification helper taking two independent row flags"
)]
pub(super) const fn row_connector_kind(
    row: &DiffRow,
    whitespace_ignored: bool,
    is_moved: bool,
) -> Option<ConnectorKind> {
    if whitespace_ignored {
        return None;
    }
    if is_moved && !matches!(row, DiffRow::Equal(_) | DiffRow::Gap) {
        return Some(ConnectorKind::Moved);
    }
    match row {
        DiffRow::Added(_) => Some(ConnectorKind::Added),
        DiffRow::Removed(_) => Some(ConnectorKind::Removed),
        DiffRow::Modified { .. } => Some(ConnectorKind::Modified),
        DiffRow::Equal(_) | DiffRow::Gap => None,
    }
}

/// Computes `(kind, row_in_hunk, hunk_len)` for `row_idx` inside its contiguous changed band.
pub(super) fn row_hunk_band(
    rows: &[kode_git::DiffViewRow],
    moved: &MovedLineMask,
    row_idx: usize,
) -> Option<(ConnectorKind, usize, usize)> {
    let kind_at = |idx: usize| -> Option<ConnectorKind> {
        match rows.get(idx)? {
            kode_git::DiffViewRow::Content { row, whitespace_ignored, .. } => {
                row_connector_kind(row, *whitespace_ignored, moved.is_row_moved(idx))
            }
            kode_git::DiffViewRow::UnchangedFold { .. } => None,
        }
    };
    let kind = kind_at(row_idx)?;
    let mut start = row_idx;
    while start > 0 && kind_at(start - 1) == Some(kind) {
        start -= 1;
    }
    let mut end = row_idx + 1;
    while kind_at(end) == Some(kind) {
        end += 1;
    }
    Some((kind, row_idx - start, end - start))
}

/// Maps each visible hunk's first changed row index to `(HunkId, 1-based ordinal)`.
///
/// Mirrors `kode_git::DiffDocument::hunk_row_positions` so every changed hunk displays a
/// clickable center-gutter `>>` revert button targeting its exact `HunkId`.
pub(super) fn hunk_first_rows(
    rows: &[kode_git::DiffViewRow],
) -> std::collections::BTreeMap<usize, (kode_git::HunkId, usize)> {
    let mut seen = std::collections::BTreeSet::new();
    let mut map = std::collections::BTreeMap::new();
    let mut ordinal = 1_usize;
    for (row_idx, row) in rows.iter().enumerate() {
        if let kode_git::DiffViewRow::Content {
            hunk_id: Some(id),
            whitespace_ignored: false,
            row: content,
            ..
        } = row
            && !matches!(content, DiffRow::Equal(_))
            && seen.insert(*id)
        {
            map.insert(row_idx, (*id, ordinal));
            ordinal += 1;
        }
    }
    map
}

/// Returns the first visible row index owned by `active_hunk` (`0`-based among visible hunks).
///
/// Matches `kode_git::DiffDocument::hunk_row_positions` so gutter `>>`/`<<` buttons target only
/// the exact hunk acted on by `DiffRevertActiveHunk` / `DiffStageActiveHunk`.
#[cfg(test)]
pub(super) fn active_hunk_first_row(
    rows: &[kode_git::DiffViewRow],
    active_hunk: usize,
) -> Option<usize> {
    let mut seen = std::collections::BTreeSet::new();
    let mut ordinal = 0_usize;
    for (row_idx, row) in rows.iter().enumerate() {
        if let kode_git::DiffViewRow::Content {
            hunk_id: Some(id),
            whitespace_ignored: false,
            ..
        } = row
            && seen.insert(*id)
        {
            if ordinal == active_hunk {
                return Some(row_idx);
            }
            ordinal += 1;
        }
    }
    None
}

pub(super) const fn connector_kind_style(styles: &GitDiffStyles, kind: ConnectorKind) -> StyleId {
    match kind {
        ConnectorKind::Added => styles.diff_connector_add,
        ConnectorKind::Removed => styles.diff_connector_del,
        ConnectorKind::Modified | ConnectorKind::Moved => styles.diff_connector_mod,
    }
}
