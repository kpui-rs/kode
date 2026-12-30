// @author kongweiguang
#![deny(unsafe_code)]

//! Retained `kpui::kit::OverviewRuler` model construction and emission for diff panes.

use kode_core::i18n::ArgValue;
use kode_git::diff_engine::MovedLineMask;
use kpui::kit::{LocalOffset, OverviewMark, OverviewRuler, OverviewRulerStyles, OverviewViewport};
use kpui::prelude::{NodeKey, Route, SlotWriter, StyleId};

use super::super::super::editor::overview_ruler::{
    OVERVIEW_MARK_OFFSET_X_PX, OVERVIEW_MARK_WIDTH_PX, compute_mark_fractions,
};
use super::super::gutter_widgets::fixed_box;
use super::{
    MAX_CLICKABLE_OVERVIEW_TICKS, MIN_OVERVIEW_TICK_H_PX, OVERVIEW_RULER_WIDTH_PX, OverviewTick,
    collect_overview_ticks, overview_mark_color, resolve_tick_jump_msg,
};
use crate::workbench_app::controller::{DiffViewData, GitLogController};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::theme::ThemeColors;

/// Builds the `kpui::kit::OverviewRuler` model for the diff strip preserving exact hunk ordinals.
#[must_use]
pub(in crate::workbench_app::emit::diff) fn build_overview_ruler(
    ticks: &[OverviewTick],
    total_visual: usize,
    scroll_row: usize,
    visible_rows: usize,
    colors: ThemeColors,
    jump_route: Route<u64>,
) -> OverviewRuler {
    let track_h =
        (visible_rows.max(1) as f32 * GitLogController::DIFF_ROW_HEIGHT_PX as f32).max(24.0);
    let denom = total_visual.max(1) as f32;
    let marks = ticks
        .iter()
        .take(MAX_CLICKABLE_OVERVIEW_TICKS)
        .filter_map(|tick| {
            let WorkbenchMsg::DiffJumpToHunk(target_ordinal) =
                resolve_tick_jump_msg(tick.hunk_ordinal)
            else {
                return None;
            };
            let label = tr_args(
                "git-diff-overview-mark-a11y",
                &[("index", ArgValue::Int(tick.hunk_ordinal as i64 + 1))],
            );
            let (start_frac, end_frac) = compute_mark_fractions(
                tick.start_visual as u64,
                tick.end_visual.saturating_sub(1).max(tick.start_visual) as u64,
                total_visual,
                visible_rows,
                track_h,
                false,
            );
            Some(
                OverviewMark::new(start_frac, end_frac, overview_mark_color(tick.kind, colors))
                    .with_a11y_label(label)
                    .with_action(jump_route.bind(target_ordinal)),
            )
        })
        .collect();
    let vp_start = (scroll_row.min(total_visual) as f32 / denom).clamp(0.0, 1.0);
    let vp_end = (scroll_row
        .saturating_add(visible_rows.max(1))
        .min(total_visual) as f32
        / denom)
        .clamp(vp_start, 1.0);
    OverviewRuler::new(marks)
        .with_a11y_label(tr("git-diff-overview-ruler-a11y"))
        .with_width_px(OVERVIEW_MARK_WIDTH_PX)
        .with_min_mark_height_px(MIN_OVERVIEW_TICK_H_PX)
        .with_min_viewport_height_px(14.0)
        .with_viewport(OverviewViewport::new(
            vp_start,
            vp_end,
            kpui::kit::with_alpha(colors.text_muted, 0.16),
        ))
}

/// Emits the unified `14px` right-edge overview track with crisp `4px` right-aligned change marks.
pub(in crate::workbench_app::emit::diff) fn emit_overview_ruler(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &DiffViewData,
    moved: &MovedLineMask,
    parent: NodeKey,
    visible_rows: usize,
    word_wrap: bool,
) {
    let (ticks, total_visual) = collect_overview_ticks(&diff.rows, moved, diff.layout, word_wrap);
    if ticks.is_empty() && total_visual <= visible_rows {
        return;
    }
    let track_h =
        (visible_rows.max(1) as f32 * GitLogController::DIFF_ROW_HEIGHT_PX as f32).max(24.0);
    let colors = context.shell.theme.colors();
    let ruler = build_overview_ruler(
        &ticks,
        total_visual,
        diff.scroll_row,
        visible_rows,
        colors,
        context.routes.diff_jump_to_hunk,
    );
    // Use `StyleId::DEFAULT` (`AlignItems::Stretch`) so zero-height Canvas children never shift
    // downward by `height / 2` under `fit_row`'s `AlignItems::Center`.
    let ruler_styles = OverviewRulerStyles::uniform(StyleId::DEFAULT);
    let track_style = context.styles.shell.editor.overview_ruler_track;

    writer.begin_container(parent, track_style);
    if let Some(ov) = fixed_box(OVERVIEW_RULER_WIDTH_PX, track_h) {
        writer.set_layout_override(ov);
    }
    if total_visual > visible_rows
        && let Some(vp) = ruler.viewport()
    {
        let vp_w = (OVERVIEW_RULER_WIDTH_PX - 2.0).max(2.0);
        let vp_ruler = OverviewRuler::new(Vec::new())
            .with_a11y_label(tr("git-diff-overview-ruler-a11y"))
            .with_width_px(vp_w)
            .with_min_viewport_height_px(14.0)
            .with_viewport(vp);
        writer.begin_container(parent.child(1), StyleId::DEFAULT);
        LocalOffset::apply_box(writer, 1.0, 0.0, vp_w, track_h);
        vp_ruler.emit(writer, parent.child(1).child(1), track_h, ruler_styles);
        writer.end();
    }
    let marks_only = OverviewRuler::new(ruler.marks().to_vec())
        .with_a11y_label(tr("git-diff-overview-ruler-a11y"))
        .with_width_px(OVERVIEW_MARK_WIDTH_PX)
        .with_min_mark_height_px(MIN_OVERVIEW_TICK_H_PX);
    if !marks_only.marks().is_empty() {
        writer.begin_container(parent.child(3), StyleId::DEFAULT);
        LocalOffset::apply_box(
            writer,
            OVERVIEW_MARK_OFFSET_X_PX,
            0.0,
            OVERVIEW_MARK_WIDTH_PX,
            track_h,
        );
        marks_only.emit(writer, parent.child(2), track_h, ruler_styles);
        writer.end();
    }
    writer.end();
}
