// @author kongweiguang

//! Theme-tokenized styles for the 1:1 Diff viewer and 3-pane bottom Git Log panel.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, DisplayMode, Edges, Px, Sizing, StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, PaintStyle, ScrollGutterPolicy};
use kpui::types::{Color, Corners};

use super::super::{card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgba};

/// Registered style handles for both the Diff viewer and the 3-pane bottom Git Log.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GitDiffStyles {
    pub(crate) diff_toolbar: StyleId,
    pub(crate) diff_icon_btn: StyleId,
    pub(crate) diff_icon_btn_active: StyleId,
    pub(crate) diff_badge: StyleId,
    pub(crate) diff_scroll: StyleId,
    pub(crate) diff_row: StyleId,
    pub(crate) diff_row_add: StyleId,
    pub(crate) diff_row_del: StyleId,
    pub(crate) diff_row_mod: StyleId,
    pub(crate) diff_row_gap: StyleId,
    pub(crate) diff_fold_bar: StyleId,
    pub(crate) diff_pane: StyleId,
    pub(crate) diff_gutter: StyleId,
    pub(crate) diff_divider_v: StyleId,
    pub(crate) diff_divider_h: StyleId,
    pub(crate) diff_connector_add: StyleId,
    pub(crate) diff_connector_del: StyleId,
    pub(crate) diff_connector_mod: StyleId,
    pub(crate) diff_connector_bar: StyleId,
    pub(crate) log_root: StyleId,
    pub(crate) log_rail: StyleId,
    pub(crate) log_refs_pane: StyleId,
    pub(crate) log_center_pane: StyleId,
    pub(crate) log_details_pane: StyleId,
    pub(crate) log_filter_bar: StyleId,
    pub(crate) log_row: StyleId,
    pub(crate) log_row_selected: StyleId,
    pub(crate) log_meta_box: StyleId,
    pub(crate) log_files_box: StyleId,
    pub(crate) log_stat_add: StyleId,
    pub(crate) log_stat_del: StyleId,
    pub(crate) log_stat_empty: StyleId,
    pub(crate) log_lane_colors: [StyleId; 6],
    pub(crate) log_chip: StyleId,
    pub(crate) log_chip_active: StyleId,
    pub(crate) log_status_badge: StyleId,
}

/// Registers every Diff and Git Log style using active Dark or Light theme tokens.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<GitDiffStyles, RegisterError> {
    let diff = register_diff_styles(setup, colors)?;
    let log = register_log_styles(setup, colors)?;
    Ok(GitDiffStyles {
        diff_toolbar: diff.toolbar,
        diff_icon_btn: diff.icon_btn,
        diff_icon_btn_active: diff.icon_btn_active,
        diff_badge: diff.badge,
        diff_scroll: diff.scroll,
        diff_row: diff.row,
        diff_row_add: diff.row_add,
        diff_row_del: diff.row_del,
        diff_row_mod: diff.row_mod,
        diff_row_gap: diff.row_gap,
        diff_fold_bar: diff.fold_bar,
        diff_pane: diff.pane,
        diff_gutter: diff.gutter,
        diff_divider_v: diff.divider_v,
        diff_divider_h: diff.divider_h,
        diff_connector_add: diff.connector_add,
        diff_connector_del: diff.connector_del,
        diff_connector_mod: diff.connector_mod,
        diff_connector_bar: diff.connector_bar,
        log_root: log.root,
        log_rail: log.rail,
        log_refs_pane: log.refs_pane,
        log_center_pane: log.center_pane,
        log_details_pane: log.details_pane,
        log_filter_bar: log.filter_bar,
        log_row: log.row,
        log_row_selected: log.row_selected,
        log_meta_box: log.meta_box,
        log_files_box: log.files_box,
        log_stat_add: log.stat_add,
        log_stat_del: log.stat_del,
        log_stat_empty: log.stat_empty,
        log_lane_colors: log.lane_colors,
        log_chip: log.chip,
        log_chip_active: log.chip_active,
        log_status_badge: log.status_badge,
    })
}

struct DiffStyleGroup {
    toolbar: StyleId,
    icon_btn: StyleId,
    icon_btn_active: StyleId,
    badge: StyleId,
    scroll: StyleId,
    row: StyleId,
    row_add: StyleId,
    row_del: StyleId,
    row_mod: StyleId,
    row_gap: StyleId,
    fold_bar: StyleId,
    pane: StyleId,
    gutter: StyleId,
    divider_v: StyleId,
    divider_h: StyleId,
    connector_add: StyleId,
    connector_del: StyleId,
    connector_mod: StyleId,
    connector_bar: StyleId,
}

struct LogStyleGroup {
    root: StyleId,
    rail: StyleId,
    refs_pane: StyleId,
    center_pane: StyleId,
    details_pane: StyleId,
    filter_bar: StyleId,
    row: StyleId,
    row_selected: StyleId,
    meta_box: StyleId,
    files_box: StyleId,
    stat_add: StyleId,
    stat_del: StyleId,
    stat_empty: StyleId,
    lane_colors: [StyleId; 6],
    chip: StyleId,
    chip_active: StyleId,
    status_badge: StyleId,
}

fn register_diff_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DiffStyleGroup, RegisterError> {
    let add_bg = tint(colors.git_a, 34);
    let del_bg = tint(colors.git_d, 34);
    let mod_bg = tint(colors.git_m, 28);
    let gap_bg = tint(colors.text_dim, 16);
    let toolbar_l = pad_row(grow(), 34.0, 8.0, 8.0, 6.0);
    let badge_l = pad_row(Sizing::FitContent, 20.0, 6.0, 6.0, 0.0);
    let fold_l = pad_row(grow(), 22.0, 10.0, 10.0, 6.0);
    let pane_l = pad_row(grow_min_zero(), 21.0, 4.0, 6.0, 0.0);
    let gutter_l =
        pad_row(fixed(42.0), 21.0, 4.0, 6.0, 0.0).with_justify_content(JustifyContent::End);
    let scroll_l = column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch)
        .with_display(DisplayMode::Scroll)
        .with_scroll_gutter(ScrollGutterPolicy::Overlay);
    let div_v_l = column(fixed(1.0), grow(), no_padding(), AlignItems::Stretch);
    let div_h_l = row(grow(), fixed(1.0), no_padding(), AlignItems::Stretch);
    let tb = container(setup, toolbar_l, colors.dock, colors.text_body, Px(12.0))?;
    let bd = card(
        setup,
        badge_l,
        colors.card_elevated,
        colors.text_muted,
        Px(11.0),
        colors.divider,
        Px(4.0),
    )?;
    let fl = container(
        setup,
        fold_l,
        colors.card_elevated,
        colors.text_muted,
        Px(11.5),
    )?;
    let sc = container(setup, scroll_l, colors.card, colors.text_body, Px(12.5))?;
    let pn = container(
        setup,
        pane_l,
        Color::TRANSPARENT,
        colors.text_body,
        Px(12.5),
    )?;
    let gt = container(
        setup,
        gutter_l,
        Color::TRANSPARENT,
        colors.gutter_dim,
        Px(11.5),
    )?;
    let dv = container(setup, div_v_l, colors.divider, colors.divider, Px(10.0))?;
    let dh = container(setup, div_h_l, colors.divider, colors.divider, Px(10.0))?;
    let (conn_add, conn_del, conn_mod, conn_bar) = register_connector_styles(setup, colors)?;
    Ok(DiffStyleGroup {
        toolbar: tb,
        icon_btn: compact_icon(setup, Color::TRANSPARENT, colors.text_muted)?,
        icon_btn_active: compact_icon(setup, colors.accent_soft, colors.accent)?,
        badge: bd,
        scroll: sc,
        row: row_style(setup, Color::TRANSPARENT, colors.text_body, 21.0)?,
        row_add: row_style(setup, add_bg, colors.text_body, 21.0)?,
        row_del: row_style(setup, del_bg, colors.text_body, 21.0)?,
        row_mod: row_style(setup, mod_bg, colors.text_body, 21.0)?,
        row_gap: row_style(setup, gap_bg, colors.text_dim, 21.0)?,
        fold_bar: fl,
        pane: pn,
        gutter: gt,
        divider_v: dv,
        divider_h: dh,
        connector_add: conn_add,
        connector_del: conn_del,
        connector_mod: conn_mod,
        connector_bar: conn_bar,
    })
}

fn register_connector_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let conn_l = column(fixed(4.0), grow(), no_padding(), AlignItems::Stretch);
    let conn_bar_l = row(grow(), fixed(4.0), no_padding(), AlignItems::Center).with_gap(Px(2.0));
    Ok((
        container(setup, conn_l, colors.git_a, colors.git_a, Px(10.0))?,
        container(setup, conn_l, colors.git_d, colors.git_d, Px(10.0))?,
        container(setup, conn_l, colors.git_m, colors.git_m, Px(10.0))?,
        container(
            setup,
            conn_bar_l,
            colors.card_elevated,
            colors.divider,
            Px(10.0),
        )?,
    ))
}

fn pad_row(
    width: Sizing,
    height: f32,
    left: f32,
    right: f32,
    gap: f32,
) -> kpui::prelude::LayoutStyle {
    row(
        width,
        fixed(height),
        Edges::new(Px(0.0), Px(right), Px(0.0), Px(left)),
        AlignItems::Center,
    )
    .with_gap(Px(gap))
}

fn register_log_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<LogStyleGroup, RegisterError> {
    let lp = [
        colors.accent,
        colors.git_a,
        colors.warn,
        colors.git_d,
        colors.syn_num,
        colors.syn_type,
    ];
    let lane_colors = [
        lane_dot_style(setup, lp[0])?,
        lane_dot_style(setup, lp[1])?,
        lane_dot_style(setup, lp[2])?,
        lane_dot_style(setup, lp[3])?,
        lane_dot_style(setup, lp[4])?,
        lane_dot_style(setup, lp[5])?,
    ];
    let rail = pad_col(fixed(28.0), grow_min_zero(), 4.0, 0.0, 2.0, true);
    let refs = pad_col(fixed(164.0), grow_min_zero(), 4.0, 6.0, 2.0, false);
    let center = column(
        grow_min_zero(),
        grow_min_zero(),
        no_padding(),
        AlignItems::Stretch,
    );
    let details = column(
        fixed(300.0),
        grow_min_zero(),
        no_padding(),
        AlignItems::Stretch,
    );
    let filter = row(
        grow(),
        fixed(28.0),
        Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(6.0)),
        AlignItems::Center,
    )
    .with_gap(Px(4.0));
    let meta = pad_col(grow(), Sizing::FitContent, 6.0, 8.0, 3.0, false);
    let files = pad_col(grow(), grow_min_zero(), 4.0, 6.0, 1.0, false);
    let root_layout = row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch);
    Ok(LogStyleGroup {
        root: container(setup, root_layout, colors.dock, colors.text_body, Px(12.0))?,
        rail: container(setup, rail, colors.card, colors.text_muted, Px(12.0))?,
        refs_pane: container(setup, refs, colors.dock, colors.text_body, Px(12.0))?,
        center_pane: container(setup, center, colors.card, colors.text_body, Px(12.0))?,
        details_pane: container(setup, details, colors.dock, colors.text_body, Px(12.0))?,
        filter_bar: container(setup, filter, colors.dock, colors.text_muted, Px(11.5))?,
        row: row_style(setup, Color::TRANSPARENT, colors.text_body, 22.0)?,
        row_selected: row_style(setup, colors.active_row, colors.text_body, 22.0)?,
        meta_box: container(
            setup,
            meta,
            colors.card_elevated,
            colors.text_body,
            Px(11.5),
        )?,
        files_box: container(setup, files, colors.dock, colors.text_body, Px(11.5))?,
        stat_add: stat_block(setup, colors.git_a)?,
        stat_del: stat_block(setup, colors.git_d)?,
        stat_empty: stat_block(setup, tint(colors.text_dim, 60))?,
        lane_colors,
        chip: chip_style(setup, Color::TRANSPARENT, colors.text_muted, colors.divider)?,
        chip_active: chip_style(setup, colors.accent_soft, colors.accent, colors.accent)?,
        status_badge: container(
            setup,
            row(
                fixed(18.0),
                fixed(18.0),
                Edges::new(Px(0.0), Px(2.0), Px(0.0), Px(2.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::Center),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(11.0),
        )?,
    })
}

fn pad_col(
    width: Sizing,
    height: Sizing,
    v: f32,
    h: f32,
    gap: f32,
    center: bool,
) -> kpui::prelude::LayoutStyle {
    let align = if center {
        AlignItems::Center
    } else {
        AlignItems::Stretch
    };
    column(width, height, Edges::new(Px(v), Px(h), Px(v), Px(h)), align).with_gap(Px(gap))
}

fn tint(base: Color, alpha: u8) -> Color {
    let [r, g, b, _] = base.to_rgba8_premul();
    rgba(r, g, b, alpha)
}

fn row_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    foreground: Color,
    height: f32,
) -> Result<StyleId, RegisterError> {
    container(
        setup,
        row(
            grow(),
            fixed(height),
            Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(4.0)),
            AlignItems::Center,
        )
        .with_gap(Px(4.0)),
        background,
        foreground,
        Px(12.0),
    )
}

fn compact_icon(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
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
                    .with_corner_radii(Corners::all(Px(4.0)))
                    .with_font_size(Px(12.0)),
            ),
    )
}

fn chip_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    foreground: Color,
    border: Color,
) -> Result<StyleId, RegisterError> {
    card(
        setup,
        row(
            Sizing::FitContent,
            fixed(20.0),
            Edges::new(Px(0.0), Px(5.0), Px(0.0), Px(5.0)),
            AlignItems::Center,
        ),
        background,
        foreground,
        Px(11.0),
        border,
        Px(4.0),
    )
}

fn stat_block(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                fixed(5.0),
                fixed(8.0),
                no_padding(),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(color))
                    .with_corner_radii(Corners::all(Px(1.0))),
            ),
    )
}

fn lane_dot_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                fixed(8.0),
                fixed(8.0),
                no_padding(),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(color))
                    .with_corner_radii(Corners::all(Px(4.0))),
            ),
    )
}
