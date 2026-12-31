// @author kongweiguang

//! Theme-tokenized styles for the 1:1 Diff viewer and 3-pane bottom Git Log panel.

mod log_styles;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, CursorIcon, DisplayMode, LayoutStyle, Px, Sizing, StyleId, TransitionSpec,
    ValueState,
};
use kpui::style::{AlignItems, JustifyContent, ScrollGutterPolicy};
use kpui::types::{Color, Corners};

use super::super::tokens::{self, FONT_MICRO, FONT_STATUS, FONT_TITLE, TIGHT_GAP};
use super::super::{
    card, column, container, fixed, grow, grow_min_zero, mono_container, no_padding, row,
};
use super::spec::{bg_only, clip_all, hover_active, interactive, ov_bg_fg, pad_lr, pad_row, paint_box};
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Registered style handles for both the Diff viewer and the 3-pane bottom Git Log.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GitDiffStyles {
    pub(crate) diff_toolbar: StyleId,
    pub(crate) diff_icon_btn: StyleId,
    pub(crate) diff_icon_btn_active: StyleId,
    pub(crate) diff_badge: StyleId,
    pub(crate) diff_scroll: StyleId,
    pub(crate) diff_body_row: StyleId,
    pub(crate) diff_header_row: StyleId,
    pub(crate) diff_half_header: StyleId,
    pub(crate) diff_row: StyleId,
    pub(crate) diff_row_add: StyleId,
    pub(crate) diff_row_del: StyleId,
    pub(crate) diff_half_pane: StyleId,
    pub(crate) diff_half_pane_add: StyleId,
    pub(crate) diff_half_pane_del: StyleId,
    pub(crate) diff_half_pane_mod: StyleId,
    pub(crate) diff_half_pane_gap: StyleId,
    pub(crate) diff_intraline_add_bg: StyleId,
    pub(crate) diff_intraline_del_bg: StyleId,
    pub(crate) diff_fold_bar: StyleId,
    pub(crate) diff_pane: StyleId,
    pub(crate) diff_path_slot: StyleId,
    pub(crate) diff_gutter: StyleId,
    pub(crate) diff_divider_v: StyleId,
    pub(crate) diff_divider_h: StyleId,
    pub(crate) diff_center_gutter: StyleId,
    pub(crate) diff_hunk_arrow_btn: StyleId,
    pub(crate) diff_connector_add: StyleId,
    pub(crate) diff_connector_del: StyleId,
    pub(crate) diff_connector_mod: StyleId,
    pub(crate) diff_connector_bar: StyleId,
    pub(crate) scroll_track_top: StyleId,
    pub(crate) scroll_track_mid: StyleId,
    pub(crate) scroll_track_bot: StyleId,
    pub(crate) log_root: StyleId,
    pub(crate) log_rail: StyleId,
    pub(crate) log_refs_pane: StyleId,
    pub(crate) log_center_pane: StyleId,
    pub(crate) log_details_pane: StyleId,
    pub(crate) log_details_scroll: StyleId,
    pub(crate) log_filter_bar: StyleId,
    pub(crate) log_filter_text: StyleId,
    pub(crate) log_filter_placeholder: StyleId,
    pub(crate) log_options_bar: StyleId,
    pub(crate) log_row: StyleId,
    pub(crate) log_row_selected: StyleId,
    pub(crate) log_meta_box: StyleId,
    pub(crate) log_details_subject: StyleId,
    pub(crate) log_details_body: StyleId,
    pub(crate) log_author_row: StyleId,
    pub(crate) log_author_email: StyleId,
    pub(crate) log_files_box: StyleId,
    pub(crate) log_lane_colors: [StyleId; 6],
    pub(crate) log_chip: StyleId,
    pub(crate) log_chip_active: StyleId,
    pub(crate) log_group_header: StyleId,
    pub(crate) log_ref_pill_head: StyleId,
    pub(crate) log_ref_pill_local: StyleId,
    pub(crate) log_ref_pill_remote: StyleId,
    pub(crate) log_ref_pill_tag: StyleId,
    pub(crate) log_ref_pill_overflow: StyleId,
    pub(crate) log_parent_link: StyleId,
    pub(crate) log_visually_hidden: StyleId,
    pub(crate) log_header_tab: StyleId,
    pub(crate) log_header_tab_active: StyleId,
}

/// Shared layout geometry for every 50/50 side-by-side half pane (`min: 0` enforces equal split).
pub(crate) fn half_pane_layout() -> LayoutStyle {
    row(grow_min_zero(), fixed(GitLogController::DIFF_ROW_HEIGHT_PX as f32), pad_lr(0.0, tokens::spacing().s4().0), AlignItems::Center)
}

/// Shared layout geometry for diff fold bars matching `DIFF_ROW_HEIGHT_PX`.
pub(crate) fn fold_bar_layout() -> LayoutStyle {
    pad_row(grow(), GitLogController::DIFF_ROW_HEIGHT_PX as f32, 10.0, 10.0, 6.0)
        .with_justify_content(JustifyContent::Center)
}

/// Shared 1px vertical divider layout used on toolbars and non-SBS separators.
pub(crate) fn divider_v_layout() -> LayoutStyle {
    column(fixed(1.0), grow(), no_padding(), AlignItems::Stretch)
}

/// Shared 1px vertical connector layout retained for compatibility with existing layout tests.
pub(crate) fn connector_v_layout() -> LayoutStyle {
    column(fixed(1.0), grow(), no_padding(), AlignItems::Stretch)
}

/// Shared 24px center Bezier gutter layout locking Side-by-Side panes in alignment.
pub(crate) fn sbs_center_gutter_layout() -> LayoutStyle {
    row(fixed(24.0), grow(), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center)
}

/// Shared layout for the Side-by-Side revision header row (`left_header | 1px | right_header`).
pub(crate) fn header_row_layout() -> LayoutStyle {
    row(grow(), fixed(GitLogController::DIFF_HEADER_HEIGHT_PX as f32), no_padding(), AlignItems::Stretch)
}

/// Shared 50/50 layout for each Side-by-Side revision header cell.
pub(crate) fn half_header_layout() -> LayoutStyle {
    pad_row(grow_min_zero(), GitLogController::DIFF_HEADER_HEIGHT_PX as f32, 8.0, 8.0, 6.0)
}

/// Registers every Diff and Git Log style using active Dark or Light theme tokens.
#[allow(clippy::too_many_lines, reason = "Flat table registering all Diff and Git Log style handles")]
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<GitDiffStyles, RegisterError> {
    let (rad, fs) = (tokens::radii(), tokens::font_scale());
    let row_h = GitLogController::DIFF_ROW_HEIGHT_PX as f32;
    let tint = |base: Color, alpha: u8| kpui::kit::with_alpha(base, f32::from(alpha) / 255.0);
    let fg = colors.text_body;
    let muted = colors.text_muted;
    let elev = colors.card_elevated;
    let div = colors.divider;

    let diff_toolbar = container(setup, pad_row(grow(), 34.0, 8.0, 8.0, 6.0), colors.dock, fg, fs.sm())?;
    let diff_icon_btn = compact_icon(setup, Color::TRANSPARENT, muted, colors, false)?;
    let diff_icon_btn_active = compact_icon(setup, colors.accent_soft, colors.accent, colors, true)?;
    let diff_badge = card(setup, pad_row(Sizing::FitContent, 20.0, 6.0, 6.0, 0.0), elev, muted, fs.xs(), div, rad.sm())?;
    let scroll_l = column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch)
        .with_display(DisplayMode::Scroll)
        .with_scroll_gutter(ScrollGutterPolicy::Overlay);
    let diff_scroll = container(setup, scroll_l, colors.card, fg, FONT_TITLE)?;
    let diff_body_row = container(setup, row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch), colors.card, fg, FONT_TITLE)?;
    let diff_header_row = container(setup, header_row_layout(), elev, muted, FONT_STATUS)?;
    let diff_half_header = container(setup, half_header_layout(), elev, muted, FONT_STATUS)?;
    let mono_row = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, bg| {
        mono_container(setup, pad_row(grow(), row_h, 4.0, 4.0, 4.0), bg, fg, Px(tokens::CODE_FONT))
    };
    let half_pane = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, bg, ink| {
        mono_container(setup, half_pane_layout(), bg, ink, Px(tokens::CODE_FONT))
    };
    let diff_fold_bar = interactive(
        setup,
        fold_bar_layout(),
        paint_box(elev, muted, FONT_STATUS),
        hover_active(ov_bg_fg(colors.active_row, fg), Some(ov_bg_fg(colors.active_surface, fg))),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )?;
    let diff_hunk_arrow_btn = interactive(
        setup,
        row(fixed(11.0), fixed(18.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center),
        paint_box(Color::TRANSPARENT, muted, fs.sm()).with_corner_radii(Corners::all(rad.sm())),
        hover_active(ov_bg_fg(colors.active_row, fg), None),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )?;
    let conn_l = connector_v_layout();
    let track = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, j| {
        container(setup, column(fixed(6.0), grow_min_zero(), no_padding(), AlignItems::Center).with_justify_content(j), Color::TRANSPARENT, Color::TRANSPARENT, FONT_MICRO)
    };
    let log = log_styles::register_log_styles(setup, colors)?;

    Ok(GitDiffStyles {
        diff_toolbar, diff_icon_btn, diff_icon_btn_active, diff_badge, diff_scroll, diff_body_row,
        diff_header_row, diff_half_header,
        diff_row: mono_row(setup, Color::TRANSPARENT)?,
        diff_row_add: mono_row(setup, tint(colors.git_a, 34))?,
        diff_row_del: mono_row(setup, tint(colors.git_d, 34))?,
        diff_half_pane: half_pane(setup, Color::TRANSPARENT, fg)?,
        diff_half_pane_add: half_pane(setup, tint(colors.git_a, 34), fg)?,
        diff_half_pane_del: half_pane(setup, tint(colors.git_d, 34), fg)?,
        diff_half_pane_mod: half_pane(setup, tint(colors.git_m, 28), fg)?,
        diff_half_pane_gap: half_pane(setup, tint(colors.text_dim, 16), colors.text_dim)?,
        diff_intraline_add_bg: bg_only(setup, tint(colors.git_a, 82))?,
        diff_intraline_del_bg: bg_only(setup, tint(colors.git_d, 82))?,
        diff_fold_bar,
        diff_pane: container(setup, pad_row(grow_min_zero(), row_h, 4.0, 6.0, 0.0), Color::TRANSPARENT, fg, FONT_TITLE)?,
        diff_path_slot: container(setup, pad_row(grow_min_zero(), row_h, 4.0, 2.0, 0.0).with_overflow(clip_all()), Color::TRANSPARENT, fg, FONT_TITLE)?,
        diff_gutter: container(setup, pad_row(fixed(42.0), row_h, 4.0, 6.0, 0.0).with_justify_content(JustifyContent::End), Color::TRANSPARENT, colors.gutter_dim, FONT_STATUS)?,
        diff_divider_v: container(setup, divider_v_layout(), div, div, FONT_MICRO)?,
        diff_divider_h: container(setup, row(grow(), fixed(1.0), no_padding(), AlignItems::Stretch), div, div, FONT_MICRO)?,
        diff_center_gutter: container(setup, sbs_center_gutter_layout(), Color::TRANSPARENT, div, FONT_MICRO)?,
        diff_hunk_arrow_btn,
        diff_connector_add: container(setup, conn_l, colors.git_a, colors.git_a, FONT_MICRO)?,
        diff_connector_del: container(setup, conn_l, colors.git_d, colors.git_d, FONT_MICRO)?,
        diff_connector_mod: container(setup, conn_l, colors.git_m, colors.git_m, FONT_MICRO)?,
        diff_connector_bar: container(setup, row(grow(), fixed(4.0), no_padding(), AlignItems::Center).with_gap(TIGHT_GAP), elev, div, FONT_MICRO)?,
        scroll_track_top: track(setup, JustifyContent::Start)?,
        scroll_track_mid: track(setup, JustifyContent::Center)?,
        scroll_track_bot: track(setup, JustifyContent::End)?,
        log_root: log.root, log_rail: log.rail, log_refs_pane: log.refs_pane,
        log_center_pane: log.center_pane, log_details_pane: log.details_pane,
        log_details_scroll: log.details_scroll, log_filter_bar: log.filter_bar,
        log_filter_text: log.filter_text, log_filter_placeholder: log.filter_placeholder,
        log_options_bar: log.options_bar, log_row: log.row, log_row_selected: log.row_selected,
        log_meta_box: log.meta_box, log_details_subject: log.details_subject,
        log_details_body: log.details_body, log_author_row: log.author_row,
        log_author_email: log.author_email, log_files_box: log.files_box,
        log_lane_colors: log.lane_colors, log_chip: log.chip, log_chip_active: log.chip_active,
        log_group_header: log.group_header, log_ref_pill_head: log.ref_pill_head,
        log_ref_pill_local: log.ref_pill_local, log_ref_pill_remote: log.ref_pill_remote,
        log_ref_pill_tag: log.ref_pill_tag, log_ref_pill_overflow: log.ref_pill_overflow,
        log_parent_link: log.parent_link, log_visually_hidden: log.visually_hidden,
        log_header_tab: log.header_tab, log_header_tab_active: log.header_tab_active,
    })
}

fn compact_icon(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    foreground: Color,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (hover_bg, hover_fg) = if active {
        (colors.accent_soft, colors.accent)
    } else {
        (colors.active_row, colors.text_body)
    };
    let layout = row(fixed(22.0), fixed(22.0), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center);
    let paint = paint_box(background, foreground, tokens::font_scale().sm())
        .with_corner_radii(Corners::all(tokens::radii().sm()));
    interactive(
        setup,
        layout,
        paint,
        hover_active(ov_bg_fg(hover_bg, hover_fg), Some(ov_bg_fg(colors.active_surface, hover_fg))),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )
}

#[cfg(test)]
mod tests;
