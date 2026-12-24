// @author kongweiguang

//! Registered layout and paint styles for the 3-pane bottom Git Log panel.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, PaintStyle};
use kpui::types::{Color, Corners};

use super::super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row,
};
use super::{pad_row, row_style, tint};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Grouped style handles for the 3-pane Git Log panel.
pub(super) struct LogStyleGroup {
    pub(super) root: StyleId,
    pub(super) rail: StyleId,
    pub(super) refs_pane: StyleId,
    pub(super) center_pane: StyleId,
    pub(super) details_pane: StyleId,
    pub(super) filter_bar: StyleId,
    pub(super) options_bar: StyleId,
    pub(super) row: StyleId,
    pub(super) row_selected: StyleId,
    pub(super) meta_box: StyleId,
    pub(super) files_box: StyleId,
    pub(super) stat_add: StyleId,
    pub(super) stat_del: StyleId,
    pub(super) stat_empty: StyleId,
    pub(super) lane_colors: [StyleId; 6],
    pub(super) chip: StyleId,
    pub(super) chip_active: StyleId,
    pub(super) status_badge: StyleId,
}

/// Registers every Git Log style token for the active Dark or Light palette.
pub(super) fn register_log_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<LogStyleGroup, RegisterError> {
    let lane_colors = register_lane_colors(setup, colors)?;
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
    let filter = pad_row(grow(), 28.0, 6.0, 6.0, 4.0);
    let options = pad_col(grow(), Sizing::FitContent, 6.0, 8.0, 4.0, false);
    let meta = pad_col(grow(), Sizing::FitContent, 6.0, 8.0, 3.0, false);
    let files = pad_col(grow(), grow_min_zero(), 4.0, 6.0, 1.0, false);
    let root_l = row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch);
    let badge_l =
        pad_row(fixed(18.0), 18.0, 2.0, 2.0, 0.0).with_justify_content(JustifyContent::Center);
    Ok(LogStyleGroup {
        root: container(setup, root_l, colors.dock, colors.text_body, Px(12.0))?,
        rail: container(setup, rail, colors.card, colors.text_muted, Px(12.0))?,
        refs_pane: container(setup, refs, colors.dock, colors.text_body, Px(12.0))?,
        center_pane: container(setup, center, colors.card, colors.text_body, Px(12.0))?,
        details_pane: container(setup, details, colors.dock, colors.text_body, Px(12.0))?,
        filter_bar: container(setup, filter, colors.dock, colors.text_muted, Px(11.5))?,
        options_bar: card(
            setup,
            options,
            colors.card_elevated,
            colors.text_body,
            Px(11.5),
            colors.divider,
            Px(4.0),
        )?,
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
            badge_l,
            Color::TRANSPARENT,
            colors.text_muted,
            Px(11.0),
        )?,
    })
}

fn register_lane_colors(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<[StyleId; 6], RegisterError> {
    Ok([
        lane_dot_style(setup, colors.accent)?,
        lane_dot_style(setup, colors.git_a)?,
        lane_dot_style(setup, colors.warn)?,
        lane_dot_style(setup, colors.git_d)?,
        lane_dot_style(setup, colors.syn_num)?,
        lane_dot_style(setup, colors.syn_type)?,
    ])
}

fn pad_col(width: Sizing, height: Sizing, v: f32, h: f32, gap: f32, center: bool) -> LayoutStyle {
    let align = if center {
        AlignItems::Center
    } else {
        AlignItems::Stretch
    };
    column(width, height, Edges::new(Px(v), Px(h), Px(v), Px(h)), align).with_gap(Px(gap))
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
