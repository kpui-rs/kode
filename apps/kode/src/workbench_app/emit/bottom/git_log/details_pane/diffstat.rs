// @author kongweiguang
#![deny(unsafe_code)]

//! Compact right-aligned `+N -M` colored diffstat counters and 5-block proportional micro bars.

use kode_core::i18n::ArgValue;
use kode_git::{CommitChangedFile, DiffstatBlock};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};
use kpui::types::{Color, Point, Px, Rect, Size, VectorCommand};

use super::super::super::super::common::RenderContext;
use super::super::graph_icons::{apply_fixed_w, emit_canvas};
use super::super::graph_palette;
use crate::workbench_app::i18n::{tr, tr_args};

const MICRO_BLOCK_W_PX: f32 = 4.5;
const MICRO_BLOCK_H_PX: f32 = 5.0;
const MICRO_BLOCK_GAP_PX: f32 = 1.5;
const MICRO_BAR_WIDTH_PX: f32 = 5.0 * MICRO_BLOCK_W_PX + 4.0 * MICRO_BLOCK_GAP_PX;

/// Aggregated `+added -removed` line totals across all changed files in one commit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::workbench_app::emit::bottom::git_log) struct CommitDiffstatTotals {
    pub(in crate::workbench_app::emit::bottom::git_log) added: u64,
    pub(in crate::workbench_app::emit::bottom::git_log) removed: u64,
}

/// Sums added and removed line counts across every changed file of a commit.
pub(in crate::workbench_app::emit::bottom::git_log) fn sum_commit_diffstat(
    files: &[CommitChangedFile],
) -> CommitDiffstatTotals {
    let mut totals = CommitDiffstatTotals::default();
    for file in files {
        totals.added = totals.added.saturating_add(file.added);
        totals.removed = totals.removed.saturating_add(file.removed);
    }
    totals
}

/// Emits compact green `+N` and red `-M` counters for the Changed Files pane header.
pub(in crate::workbench_app::emit::bottom::git_log) fn emit_header_diffstat(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    totals: CommitDiffstatTotals,
) {
    if totals.added == 0 && totals.removed == 0 {
        return;
    }
    let summary_a11y = tr_args(
        "git-w26-diffstat-a11y",
        &[
            ("added", ArgValue::Int(totals.added as i64)),
            ("removed", ArgValue::Int(totals.removed as i64)),
        ],
    );
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    writer.a11y(SemanticRole::Region, &summary_a11y);
    if totals.added > 0 {
        let add_txt = format!(" +{}", totals.added);
        writer.text_styled(node.child(1), context.styles.text.git_a, &add_txt);
    }
    if totals.removed > 0 {
        let del_txt = format!(" -{}", totals.removed);
        writer.text_styled(node.child(2), context.styles.text.git_d, &del_txt);
    }
    writer.end();
}

/// Emits right-aligned `+N -M` counters (or `binary`) plus the 5-block micro bar for one file row.
pub(in crate::workbench_app::emit::bottom::git_log) fn emit_row_diffstat(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    added: u64,
    removed: u64,
    binary: bool,
    bars: [DiffstatBlock; 5],
) {
    if binary {
        let label = tr("git-details-binary");
        writer.text_styled(node.child(1), context.styles.text.dim, &label);
        return;
    }
    if added == 0 && removed == 0 {
        return;
    }
    let palette = graph_palette(context);
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        if added > 0 {
            let add_txt = format!("+{added}");
            writer.text_styled(node.child(1), context.styles.text.git_a, &add_txt);
        }
        if added > 0 && removed > 0 {
            let gap = node.child(2);
            writer.begin_container(gap, context.styles.shell.frame.fit_row);
            apply_fixed_w(writer, 4.0);
            writer.end();
        }
        if removed > 0 {
            let del_txt = format!("-{removed}");
            writer.text_styled(node.child(3), context.styles.text.git_d, &del_txt);
        }
        let bar_gap = node.child(4);
        writer.begin_container(bar_gap, context.styles.shell.frame.fit_row);
        apply_fixed_w(writer, 6.0);
        writer.end();
        emit_five_block_bar(
            writer,
            node.child(5),
            context.styles.shell.frame.fit_row,
            bars,
            palette.added,
            palette.deleted,
            kpui::kit::with_alpha(palette.text_dim, 0.35),
        );
    });
}

/// Builds 5 crisp micro blocks representing proportional added/deleted/empty line counts.
pub(in crate::workbench_app::emit::bottom::git_log) fn build_micro_bar_commands(
    bars: [DiffstatBlock; 5],
    added_color: Color,
    deleted_color: Color,
    empty_color: Color,
) -> Vec<VectorCommand> {
    let mut cmds = Vec::with_capacity(5);
    for (idx, block) in bars.into_iter().enumerate() {
        let color = match block {
            DiffstatBlock::Added => added_color,
            DiffstatBlock::Deleted => deleted_color,
            DiffstatBlock::Empty => empty_color,
        };
        let x = idx as f32 * (MICRO_BLOCK_W_PX + MICRO_BLOCK_GAP_PX);
        cmds.push(VectorCommand::FillRect {
            rect: Rect {
                origin: Point::new(Px(x), Px(0.0)),
                size: Size::new(Px(MICRO_BLOCK_W_PX), Px(MICRO_BLOCK_H_PX)),
            },
            color,
        });
    }
    cmds
}

fn emit_five_block_bar(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: kpui::prelude::StyleId,
    bars: [DiffstatBlock; 5],
    added_color: Color,
    deleted_color: Color,
    empty_color: Color,
) {
    let cmds = build_micro_bar_commands(bars, added_color, deleted_color, empty_color);
    emit_canvas(
        writer,
        node,
        style,
        MICRO_BAR_WIDTH_PX,
        MICRO_BLOCK_H_PX,
        cmds,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_file(added: u64, removed: u64, binary: bool) -> CommitChangedFile {
        CommitChangedFile {
            path: "a.rs".to_owned(),
            old_path: None,
            status: "M".to_owned(),
            added,
            removed,
            binary,
            bars: kode_git::compute_diffstat_bars(added, removed),
        }
    }

    #[test]
    fn sums_commit_diffstat_totals_skipping_binary() {
        let totals = sum_commit_diffstat(&[
            sample_file(10, 2, false),
            sample_file(0, 0, true),
            sample_file(4, 7, false),
        ]);
        assert_eq!(totals, CommitDiffstatTotals { added: 14, removed: 9 });
    }

    #[test]
    fn micro_bar_emits_exactly_five_colored_blocks() {
        let add = Color::from_rgba8_unpremultiplied(0x3F, 0xB9, 0x50, 0xFF);
        let del = Color::from_rgba8_unpremultiplied(0xF8, 0x51, 0x49, 0xFF);
        let emp = Color::from_rgba8_unpremultiplied(0x6E, 0x76, 0x81, 0x60);
        let bars = kode_git::compute_diffstat_bars(3, 1);
        let cmds = build_micro_bar_commands(bars, add, del, emp);
        assert_eq!(cmds.len(), 5);
        let colors: Vec<Color> = cmds
            .into_iter()
            .filter_map(|cmd| match cmd {
                VectorCommand::FillRect { color, .. } => Some(color),
                _ => None,
            })
            .collect();
        assert_eq!(colors, vec![add, add, add, del, emp]);
    }
}
