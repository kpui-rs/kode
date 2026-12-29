// @author kongweiguang

//! Theme-tokenized styles for the 1:1 Diff viewer and 3-pane bottom Git Log panel.

mod extra_styles;
mod log_styles;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintOverride, PaintStyle, Px,
    Sizing, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, ScrollGutterPolicy};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens::{self, FONT_MICRO, FONT_STATUS, FONT_TITLE, TIGHT_GAP};
use super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, mono_container, no_padding, row,
};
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
    pub(crate) log_details_footer: StyleId,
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
    row(
        grow_min_zero(),
        fixed(GitLogController::DIFF_ROW_HEIGHT_PX as f32),
        Edges::new(Px(0.0), tokens::spacing().s4(), Px(0.0), Px(0.0)),
        AlignItems::Center,
    )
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

/// Shared 24px IDEA-style center Bezier gutter layout locking Side-by-Side panes in alignment.
pub(crate) fn sbs_center_gutter_layout() -> LayoutStyle {
    row(fixed(24.0), grow(), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center)
}

/// Shared layout for the Side-by-Side revision header row (`left_header | 1px | right_header`).
pub(crate) fn header_row_layout() -> LayoutStyle {
    row(
        grow(),
        fixed(GitLogController::DIFF_HEADER_HEIGHT_PX as f32),
        no_padding(),
        AlignItems::Stretch,
    )
}

/// Shared 50/50 layout for each Side-by-Side revision header cell.
pub(crate) fn half_header_layout() -> LayoutStyle {
    pad_row(
        grow_min_zero(),
        GitLogController::DIFF_HEADER_HEIGHT_PX as f32,
        8.0,
        8.0,
        6.0,
    )
}

struct DiffStyleGroup {
    toolbar: StyleId,
    icon_btn: StyleId,
    icon_btn_active: StyleId,
    badge: StyleId,
    scroll: StyleId,
    body_row: StyleId,
    header_row: StyleId,
    half_header: StyleId,
    row: StyleId,
    row_add: StyleId,
    row_del: StyleId,
    half_pane: StyleId,
    half_pane_add: StyleId,
    half_pane_del: StyleId,
    half_pane_mod: StyleId,
    half_pane_gap: StyleId,
    intraline_add_bg: StyleId,
    intraline_del_bg: StyleId,
    fold_bar: StyleId,
    pane: StyleId,
    path_slot: StyleId,
    gutter: StyleId,
    divider_v: StyleId,
    divider_h: StyleId,
    center_gutter: StyleId,
    hunk_arrow_btn: StyleId,
}

/// Registers every Diff and Git Log style using active Dark or Light theme tokens.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<GitDiffStyles, RegisterError> {
    let diff = register_diff_styles(setup, colors)?;
    let (conn_add, conn_del, conn_mod, conn_bar) = register_connector_styles(setup, colors)?;
    let (track_top, track_mid, track_bot) = register_scroll_tracks(setup)?;
    let log = log_styles::register_log_styles(setup, colors)?;
    Ok(GitDiffStyles {
        diff_toolbar: diff.toolbar,
        diff_icon_btn: diff.icon_btn,
        diff_icon_btn_active: diff.icon_btn_active,
        diff_badge: diff.badge,
        diff_scroll: diff.scroll,
        diff_body_row: diff.body_row,
        diff_header_row: diff.header_row,
        diff_half_header: diff.half_header,
        diff_row: diff.row,
        diff_row_add: diff.row_add,
        diff_row_del: diff.row_del,
        diff_half_pane: diff.half_pane,
        diff_half_pane_add: diff.half_pane_add,
        diff_half_pane_del: diff.half_pane_del,
        diff_half_pane_mod: diff.half_pane_mod,
        diff_half_pane_gap: diff.half_pane_gap,
        diff_intraline_add_bg: diff.intraline_add_bg,
        diff_intraline_del_bg: diff.intraline_del_bg,
        diff_fold_bar: diff.fold_bar,
        diff_pane: diff.pane,
        diff_path_slot: diff.path_slot,
        diff_gutter: diff.gutter,
        diff_divider_v: diff.divider_v,
        diff_divider_h: diff.divider_h,
        diff_center_gutter: diff.center_gutter,
        diff_hunk_arrow_btn: diff.hunk_arrow_btn,
        diff_connector_add: conn_add,
        diff_connector_del: conn_del,
        diff_connector_mod: conn_mod,
        diff_connector_bar: conn_bar,
        scroll_track_top: track_top,
        scroll_track_mid: track_mid,
        scroll_track_bot: track_bot,
        log_root: log.root,
        log_rail: log.rail,
        log_refs_pane: log.refs_pane,
        log_center_pane: log.center_pane,
        log_details_pane: log.details_pane,
        log_details_scroll: log.details_scroll,
        log_details_footer: log.details_footer,
        log_filter_bar: log.filter_bar,
        log_filter_text: log.filter_text,
        log_filter_placeholder: log.filter_placeholder,
        log_options_bar: log.options_bar,
        log_row: log.row,
        log_row_selected: log.row_selected,
        log_meta_box: log.meta_box,
        log_details_subject: log.details_subject,
        log_details_body: log.details_body,
        log_author_row: log.author_row,
        log_author_email: log.author_email,
        log_files_box: log.files_box,
        log_lane_colors: log.lane_colors,
        log_chip: log.chip,
        log_chip_active: log.chip_active,
        log_group_header: log.group_header,
        log_ref_pill_head: log.ref_pill_head,
        log_ref_pill_local: log.ref_pill_local,
        log_ref_pill_remote: log.ref_pill_remote,
        log_ref_pill_tag: log.ref_pill_tag,
        log_ref_pill_overflow: log.ref_pill_overflow,
        log_parent_link: extra_styles::register_parent_link_style(setup, colors)?,
        log_visually_hidden: extra_styles::register_visually_hidden_style(setup, colors)?,
        log_header_tab: extra_styles::register_header_tab_style(setup, colors, false)?,
        log_header_tab_active: extra_styles::register_header_tab_style(setup, colors, true)?,
    })
}

fn register_diff_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DiffStyleGroup, RegisterError> {
    let (rad, fs) = (tokens::radii(), tokens::font_scale());
    let row_h = GitLogController::DIFF_ROW_HEIGHT_PX as f32;
    let add_bg = tint(colors.git_a, 34);
    let del_bg = tint(colors.git_d, 34);
    let mod_bg = tint(colors.git_m, 28);
    let gap_bg = tint(colors.text_dim, 16);
    let intraline_add = tint(colors.git_a, 82);
    let intraline_del = tint(colors.git_d, 82);
    // Clip toolbar paths so long filenames never paint over the 8px gap into `+add -del` stats.
    let path_slot_l = pad_row(grow_min_zero(), row_h, 4.0, 2.0, 0.0)
        .with_overflow(kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip));
    let pane_l = pad_row(grow_min_zero(), row_h, 4.0, 6.0, 0.0);
    let gutter_l =
        pad_row(fixed(42.0), row_h, 4.0, 6.0, 0.0).with_justify_content(JustifyContent::End);
    let scroll_l = column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch)
        .with_display(DisplayMode::Scroll)
        .with_scroll_gutter(ScrollGutterPolicy::Overlay);
    let body_row_l = row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch);
    let div_h_l = row(grow(), fixed(1.0), no_padding(), AlignItems::Stretch);
    let tb_l = pad_row(grow(), 34.0, 8.0, 8.0, 6.0);
    let bd_l = pad_row(Sizing::FitContent, 20.0, 6.0, 6.0, 0.0);
    let fg = colors.text_body;
    let muted = colors.text_muted;
    let elev = colors.card_elevated;
    let div = colors.divider;
    Ok(DiffStyleGroup {
        toolbar: container(setup, tb_l, colors.dock, fg, fs.sm())?,
        icon_btn: compact_icon(setup, Color::TRANSPARENT, muted, colors, false)?,
        icon_btn_active: compact_icon(setup, colors.accent_soft, colors.accent, colors, true)?,
        badge: card(setup, bd_l, elev, muted, fs.xs(), div, rad.sm())?,
        scroll: container(setup, scroll_l, colors.card, fg, FONT_TITLE)?,
        body_row: container(setup, body_row_l, colors.card, fg, FONT_TITLE)?,
        header_row: container(setup, header_row_layout(), elev, muted, FONT_STATUS)?,
        half_header: container(setup, half_header_layout(), elev, muted, FONT_STATUS)?,
        row: row_style(setup, Color::TRANSPARENT, fg, row_h)?,
        row_add: row_style(setup, add_bg, fg, row_h)?,
        row_del: row_style(setup, del_bg, fg, row_h)?,
        half_pane: half_pane_style(setup, Color::TRANSPARENT, fg)?,
        half_pane_add: half_pane_style(setup, add_bg, fg)?,
        half_pane_del: half_pane_style(setup, del_bg, fg)?,
        half_pane_mod: half_pane_style(setup, mod_bg, fg)?,
        half_pane_gap: half_pane_style(setup, gap_bg, colors.text_dim)?,
        intraline_add_bg: intern_bg_only(setup, intraline_add)?,
        intraline_del_bg: intern_bg_only(setup, intraline_del)?,
        fold_bar: register_fold_bar_style(setup, colors)?,
        pane: container(setup, pane_l, Color::TRANSPARENT, fg, FONT_TITLE)?,
        path_slot: container(setup, path_slot_l, Color::TRANSPARENT, fg, FONT_TITLE)?,
        gutter: container(setup, gutter_l, Color::TRANSPARENT, colors.gutter_dim, FONT_STATUS)?,
        divider_v: container(setup, divider_v_layout(), div, div, FONT_MICRO)?,
        divider_h: container(setup, div_h_l, div, div, FONT_MICRO)?,
        center_gutter: container(setup, sbs_center_gutter_layout(), Color::TRANSPARENT, div, FONT_MICRO)?,
        hunk_arrow_btn: register_hunk_arrow_btn(setup, colors)?,
    })
}

fn register_fold_bar_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let fg = colors.text_body;
    intern(
        setup,
        StyleEntry::new()
            .with_layout(fold_bar_layout())
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(colors.card_elevated)).with_foreground(ColorVal::literal(colors.text_muted)).with_font_size(FONT_STATUS))
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::literal(colors.active_row)).with_foreground(ColorVal::literal(fg)))
                    .with_rule(StateMask::ACTIVE, PaintOverride::new().with_background(ColorVal::literal(colors.active_surface)).with_foreground(ColorVal::literal(fg))),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

fn register_hunk_arrow_btn(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let layout = row(fixed(11.0), fixed(18.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center);
    let paint = PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)).with_foreground(ColorVal::literal(colors.text_muted)).with_corner_radii(Corners::all(tokens::radii().sm()));
    let hover = PaintOverride::new().with_background(ColorVal::literal(colors.active_row)).with_foreground(ColorVal::literal(colors.text_body));
    intern(setup, StyleEntry::new().with_layout(layout).with_paint(paint).with_variants(VariantSet::new().with_rule(StateMask::HOVER, hover)).with_cursor(CursorIcon::Pointer).with_transition(TransitionSpec::fast()))
}

fn register_connector_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let conn_l = connector_v_layout();
    let conn_bar_l = row(grow(), fixed(4.0), no_padding(), AlignItems::Center).with_gap(TIGHT_GAP);
    Ok((
        container(setup, conn_l, colors.git_a, colors.git_a, FONT_MICRO)?,
        container(setup, conn_l, colors.git_d, colors.git_d, FONT_MICRO)?,
        container(setup, conn_l, colors.git_m, colors.git_m, FONT_MICRO)?,
        container(
            setup,
            conn_bar_l,
            colors.card_elevated,
            colors.divider,
            FONT_MICRO,
        )?,
    ))
}

fn register_scroll_tracks(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let make = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
                justify: JustifyContent| {
        let layout = column(
            fixed(6.0),
            grow_min_zero(),
            no_padding(),
            AlignItems::Center,
        )
        .with_justify_content(justify);
        container(
            setup,
            layout,
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            FONT_MICRO,
        )
    };
    Ok((
        make(setup, JustifyContent::Start)?,
        make(setup, JustifyContent::Center)?,
        make(setup, JustifyContent::End)?,
    ))
}

fn pad_row(width: Sizing, height: f32, left: f32, right: f32, gap: f32) -> LayoutStyle {
    row(
        width,
        fixed(height),
        Edges::new(Px(0.0), Px(right), Px(0.0), Px(left)),
        AlignItems::Center,
    )
    .with_gap(Px(gap))
}

fn intern_bg_only(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(background))),
    )
}

fn tint(base: Color, alpha: u8) -> Color {
    kpui::kit::with_alpha(base, f32::from(alpha) / 255.0)
}

fn row_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    foreground: Color,
    height: f32,
) -> Result<StyleId, RegisterError> {
    mono_container(
        setup,
        pad_row(grow(), height, 4.0, 4.0, 4.0),
        background,
        foreground,
        Px(tokens::CODE_FONT),
    )
}

fn half_pane_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
    mono_container(
        setup,
        half_pane_layout(),
        background,
        foreground,
        Px(tokens::CODE_FONT),
    )
}

fn compact_icon(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    foreground: Color,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let hover_bg = if active {
        colors.accent_soft
    } else {
        colors.active_row
    };
    let hover_fg = if active {
        colors.accent
    } else {
        colors.text_body
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(22.0), fixed(22.0), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(background))
                    .with_foreground(ColorVal::literal(foreground))
                    .with_corner_radii(Corners::all(tokens::radii().sm()))
                    .with_font_size(tokens::font_scale().sm()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(hover_bg))
                            .with_foreground(ColorVal::literal(hover_fg)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface))
                            .with_foreground(ColorVal::literal(hover_fg)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

#[cfg(test)]
mod tests;
