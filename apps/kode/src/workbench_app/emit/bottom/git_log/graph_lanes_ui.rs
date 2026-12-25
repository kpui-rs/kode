// @author kongweiguang

//! Bounded 10-lane vector commit graph cell classifier and text width helpers.

use kode_git::{GraphRowLayout, MAX_VISIBLE_LANES};
use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::RenderContext;

/// Pure visual lane cell representation used by both rendering and unit tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaneCellKind {
    Dot {
        color_index: u8,
        overflow_marker: bool,
    },
    PassThrough,
    BranchJoin,
    BranchFork,
    Empty,
}

/// Computes deterministic visual cells for one commit row across bounded `0..10` lanes.
pub(crate) fn lane_cells_for_row(
    layout: &GraphRowLayout,
    visible_lanes: usize,
) -> Vec<LaneCellKind> {
    let lanes = visible_lanes.clamp(1, MAX_VISIBLE_LANES);
    let node_lane = layout.node_lane as usize;
    let mut cells = Vec::with_capacity(lanes);
    for lane in 0..lanes {
        if lane == node_lane {
            cells.push(LaneCellKind::Dot {
                color_index: layout.color_index,
                overflow_marker: layout.overflowed && lane + 1 == MAX_VISIBLE_LANES,
            });
            continue;
        }
        let lane_u8 = lane as u8;
        let has_in = layout.incoming_lanes.contains(&lane_u8);
        let has_out = layout.outgoing_lanes.contains(&lane_u8);
        let kind = match (has_in, has_out) {
            (true, true) => LaneCellKind::PassThrough,
            (true, false) => LaneCellKind::BranchJoin,
            (false, true) => LaneCellKind::BranchFork,
            (false, false) => LaneCellKind::Empty,
        };
        cells.push(kind);
    }
    cells
}

/// Emits one lane dot, connector segment, or overflow marker using existing `log_lane_colors`.
pub(super) fn emit_lane_cell(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    marker: NodeKey,
    cell: LaneCellKind,
) {
    let styles = &context.styles.shell.git_diff;
    match cell {
        LaneCellKind::Dot {
            color_index,
            overflow_marker,
        } => {
            if overflow_marker {
                writer.text_static(marker, context.styles.text.warn, "+");
            } else {
                let dot_style =
                    styles.log_lane_colors[(color_index as usize) % styles.log_lane_colors.len()];
                writer.begin_container(marker, dot_style);
                writer.end();
            }
        }
        LaneCellKind::PassThrough => writer.text_static(marker, context.styles.text.dim, "│"),
        LaneCellKind::BranchJoin => writer.text_static(marker, context.styles.text.dim, "╯"),
        LaneCellKind::BranchFork => writer.text_static(marker, context.styles.text.dim, "╮"),
        LaneCellKind::Empty => writer.text_static(marker, context.styles.text.dim, " "),
    }
}

/// Returns the display column width (`1` for ASCII, `2` for wide Unicode scalars).
pub(super) fn display_width(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

/// Keeps the compact date token (`YYYY-MM-DD`) so long timestamps never crowd the subject column.
pub(super) fn compact_date(raw: &str) -> String {
    let token = raw.split_whitespace().next().unwrap_or(raw);
    truncate_width(token, 10)
}

/// Truncates text by display column width (`1` ASCII, `2` CJK/wide) and appends an ellipsis when clipped.
pub(super) fn truncate_width(text: &str, max_cols: usize) -> String {
    if max_cols == 0 || display_width(text) <= max_cols {
        return text.to_owned();
    }
    let limit = max_cols.saturating_sub(1);
    let mut used = 0_usize;
    let mut out = String::new();
    for ch in text.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > limit {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}
