// @author kongweiguang

//! Registered layout and paint styles for the 3-pane bottom Git Log panel.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintOverride, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::{self, CONTROL_GAP, FONT_STATUS};
use super::super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row,
};
use super::{pad_row, tint};
use crate::workbench_app::emit::bottom::git_log::GIT_LOG_COMMIT_ROW_HEIGHT_PX;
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
    pub(super) group_header: StyleId,
    pub(super) ref_pill_head: StyleId,
    pub(super) ref_pill_local: StyleId,
    pub(super) ref_pill_remote: StyleId,
    pub(super) ref_pill_tag: StyleId,
    pub(super) ref_pill_overflow: StyleId,
    pub(super) status_badge: StyleId,
}

/// Registers every Git Log style token for the active Dark or Light palette.
pub(super) fn register_log_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<LogStyleGroup, RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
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
        root: container(setup, root_l, colors.dock, colors.text_body, fs.sm())?,
        rail: container(setup, rail, colors.card, colors.text_muted, fs.sm())?,
        refs_pane: container(setup, refs, colors.dock, colors.text_body, fs.sm())?,
        center_pane: container(setup, center, colors.card, colors.text_body, fs.sm())?,
        details_pane: container(setup, details, colors.dock, colors.text_body, fs.sm())?,
        filter_bar: container(setup, filter, colors.dock, colors.text_muted, FONT_STATUS)?,
        options_bar: card(
            setup,
            options,
            colors.card_elevated,
            colors.text_body,
            FONT_STATUS,
            colors.divider,
            rad.sm(),
        )?,
        row: interactive_log_row(setup, colors, false)?,
        row_selected: interactive_log_row(setup, colors, true)?,
        meta_box: container(
            setup,
            meta,
            colors.card_elevated,
            colors.text_body,
            FONT_STATUS,
        )?,
        files_box: container(setup, files, colors.dock, colors.text_body, FONT_STATUS)?,
        stat_add: stat_block(setup, colors.git_a)?,
        stat_del: stat_block(setup, colors.git_d)?,
        stat_empty: stat_block(setup, tint(colors.text_dim, 60))?,
        lane_colors,
        chip: chip_style(setup, colors, false)?,
        chip_active: chip_style(setup, colors, true)?,
        group_header: group_header_style(setup, colors)?,
        ref_pill_head: ref_pill_style(setup, colors.accent)?,
        ref_pill_local: ref_pill_style(setup, colors.git_a)?,
        ref_pill_remote: ref_pill_style(setup, colors.syn_type)?,
        ref_pill_tag: ref_pill_style(setup, colors.warn)?,
        ref_pill_overflow: ref_pill_style(setup, colors.text_muted)?,
        status_badge: container(
            setup,
            badge_l,
            Color::TRANSPARENT,
            colors.text_muted,
            fs.xs(),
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

/// Registers one compact commit row while keeping selection and hover states theme-owned.
fn interactive_log_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let base_bg = if selected {
        colors.active_row
    } else {
        Color::TRANSPARENT
    };
    let hover_bg = if selected {
        colors.active_row
    } else {
        colors.hover_row
    };
    let active_bg = if selected {
        colors.accent_soft
    } else {
        colors.active_row
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(pad_row(grow(), GIT_LOG_COMMIT_ROW_HEIGHT_PX, 4.0, 4.0, 4.0))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(tokens::font_scale().sm()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new().with_background(ColorVal::literal(hover_bg)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new().with_background(ColorVal::literal(active_bg)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}

fn chip_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (bg, fg, border) = if active {
        (colors.accent_soft, colors.accent, colors.accent)
    } else {
        (Color::TRANSPARENT, colors.text_muted, colors.divider)
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                Sizing::FitContent,
                fixed(20.0),
                Edges::new(Px(0.0), CONTROL_GAP, Px(0.0), CONTROL_GAP),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(tokens::radii().sm()))
                    .with_font_size(tokens::font_scale().xs()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(if active {
                                colors.accent_soft
                            } else {
                                colors.hover_row
                            }))
                            .with_foreground(ColorVal::literal(if active {
                                colors.accent
                            } else {
                                colors.text_body
                            }))
                            .with_border_color(ColorVal::literal(if active {
                                colors.accent
                            } else {
                                colors.border_hover
                            })),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Registers the non-interactive compact section header used above ref groups.
fn group_header_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(pad_row(grow(), GIT_LOG_COMMIT_ROW_HEIGHT_PX, 4.0, 4.0, 4.0))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_dim))
                    .with_font_size(tokens::font_scale().xs()),
            ),
    )
}

/// Registers a compact, theme-friendly tinted ref pill for one semantic category.
fn ref_pill_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    let background = kpui::kit::with_alpha(color, 0.12);
    let border = kpui::kit::with_alpha(color, 0.42);
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                Sizing::FitContent,
                fixed(18.0),
                Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(4.0)),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(background))
                    .with_foreground(ColorVal::literal(color))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(4.0)))
                    .with_font_size(FONT_STATUS),
            )
            .with_variants(
                VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(kpui::kit::with_alpha(color, 0.19)))
                        .with_border_color(ColorVal::literal(kpui::kit::with_alpha(color, 0.62))),
                ),
            ),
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
                    .with_corner_radii(Corners::all(tokens::radii().sm())),
            ),
    )
}
