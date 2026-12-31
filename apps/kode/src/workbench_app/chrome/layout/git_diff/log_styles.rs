// @author kongweiguang

//! Registered layout and paint styles for the compact bottom Git Log panel.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, DisplayMode, ScrollGutterPolicy};
use kpui::types::{Color, Corners, FontWeight, StateMask, WhiteSpace};

use super::super::super::tokens::{self, FONT_STATUS};
use super::super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row,
};
use super::super::spec::{
    bottom_line, clip_all, hover_active, interactive, is_dark, ov_bg, ov_bg_fg, ov_fg, pad_lr,
    pad_row, pad_vh, paint_box, paint_card, text_role,
};
use crate::workbench_app::emit::bottom::git_log::GIT_LOG_COMMIT_ROW_HEIGHT_PX;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Fixed widths and heights shared across the 3-segment header and rail.
const LOG_RAIL_W: f32 = 34.0;
const LOG_HEADER_H: f32 = 36.0;
const LOG_BRANCHES_W: f32 = 200.0;
const LOG_DETAILS_W: f32 = 340.0;
const LOG_RADIUS_ROW: f32 = 6.0;

/// Grouped style handles for the 3-pane Git Log panel.
pub(super) struct LogStyleGroup {
    pub(super) root: StyleId,
    pub(super) rail: StyleId,
    pub(super) refs_pane: StyleId,
    pub(super) center_pane: StyleId,
    pub(super) details_pane: StyleId,
    pub(super) details_scroll: StyleId,
    pub(super) filter_bar: StyleId,
    pub(super) filter_text: StyleId,
    pub(super) filter_placeholder: StyleId,
    pub(super) options_bar: StyleId,
    pub(super) row: StyleId,
    pub(super) row_selected: StyleId,
    pub(super) meta_box: StyleId,
    pub(super) details_subject: StyleId,
    pub(super) details_body: StyleId,
    pub(super) author_row: StyleId,
    pub(super) author_email: StyleId,
    pub(super) files_box: StyleId,
    pub(super) lane_colors: [StyleId; 6],
    pub(super) chip: StyleId,
    pub(super) chip_active: StyleId,
    pub(super) group_header: StyleId,
    pub(super) ref_pill_head: StyleId,
    pub(super) ref_pill_local: StyleId,
    pub(super) ref_pill_remote: StyleId,
    pub(super) ref_pill_tag: StyleId,
    pub(super) ref_pill_overflow: StyleId,
    pub(super) parent_link: StyleId,
    pub(super) visually_hidden: StyleId,
    pub(super) header_tab: StyleId,
    pub(super) header_tab_active: StyleId,
}

/// Registers every proportioned Git Log style token for the active Dark or Light palette.
#[allow(clippy::too_many_lines, reason = "Single flat table registering all Git Log style handles")]
pub(super) fn register_log_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<LogStyleGroup, RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = clip_all();
    let dark = is_dark(colors.card);
    let (pill_bg, pill_border) = if dark {
        (Color::from_rgba8_unpremultiplied(0x2B, 0x2D, 0x30, 0xFF), Color::from_rgba8_unpremultiplied(0x4E, 0x51, 0x57, 0xFF))
    } else {
        (colors.card_elevated, colors.divider)
    };
    let (pill_head_bg, pill_head_border) = if dark {
        (Color::from_rgba8_unpremultiplied(0x33, 0x35, 0x38, 0xFF), Color::from_rgba8_unpremultiplied(0x5E, 0x62, 0x69, 0xFF))
    } else {
        (colors.card_elevated, colors.divider)
    };
    let col_pad = |w, h, v, hp, gap, center| {
        let align = if center { AlignItems::Center } else { AlignItems::Stretch };
        column(w, h, pad_vh(v, hp), align).with_gap(Px(gap))
    };
    let lane_colors = [
        lane_dot_style(setup, colors.accent)?,
        lane_dot_style(setup, colors.git_a)?,
        lane_dot_style(setup, colors.warn)?,
        lane_dot_style(setup, colors.git_d)?,
        lane_dot_style(setup, colors.syn_num)?,
        lane_dot_style(setup, colors.syn_type)?,
    ];
    let details_scroll_l = column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch)
        .with_display(DisplayMode::Scroll)
        .with_scroll_gutter(ScrollGutterPolicy::Overlay)
        .with_overflow(clip);
    Ok(LogStyleGroup {
        root: container(setup, row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch), colors.card, colors.text_body, fs.sm())?,
        rail: container(setup, col_pad(fixed(LOG_RAIL_W), grow_min_zero(), 6.0, 0.0, 4.0, true), colors.card, colors.text_muted, fs.sm())?,
        refs_pane: container(setup, col_pad(fixed(LOG_BRANCHES_W), grow_min_zero(), 0.0, 0.0, 0.0, false), colors.card, colors.text_body, fs.sm())?,
        center_pane: container(setup, column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, colors.text_body, fs.sm())?,
        details_pane: container(setup, column(fixed(LOG_DETAILS_W), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, colors.text_body, fs.sm())?,
        details_scroll: container(setup, details_scroll_l, colors.card, colors.text_body, fs.sm())?,
        filter_bar: container(setup, pad_row(grow_min_zero(), LOG_HEADER_H, 8.0, 10.0, 6.0).with_overflow(clip), colors.card, colors.text_muted, FONT_STATUS)?,
        filter_text: text_role(setup, colors.text_body, fs.base(), FontWeight::NORMAL, WhiteSpace::NoWrap, true)?,
        filter_placeholder: text_role(setup, colors.text_dim, fs.sm(), FontWeight::NORMAL, WhiteSpace::NoWrap, true)?,
        options_bar: card(setup, col_pad(grow(), Sizing::FitContent, 8.0, 10.0, 4.0, false), colors.card_elevated, colors.text_body, FONT_STATUS, colors.divider, rad.md())?,
        row: interactive_log_row(setup, colors, false)?,
        row_selected: interactive_log_row(setup, colors, true)?,
        meta_box: container(setup, col_pad(grow_min_zero(), Sizing::FitContent, 6.0, 10.0, 4.0, false), colors.card, colors.text_body, FONT_STATUS)?,
        details_subject: text_role(setup, colors.text_body, Px(12.5), FontWeight::NORMAL, WhiteSpace::Normal, false)?,
        details_body: text_role(setup, colors.text_muted, Px(11.5), FontWeight::NORMAL, WhiteSpace::Normal, false)?,
        author_row: container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(Px(6.0)).with_overflow(clip), Color::TRANSPARENT, colors.text_body, Px(11.5))?,
        author_email: text_role(setup, colors.text_muted, Px(11.5), FontWeight::NORMAL, WhiteSpace::NoWrap, true)?,
        files_box: container(setup, col_pad(grow(), Sizing::FitContent, 0.0, 10.0, 1.0, false), colors.card, colors.text_body, FONT_STATUS)?,
        lane_colors,
        chip: chip_style(setup, colors, false)?,
        chip_active: chip_style(setup, colors, true)?,
        group_header: interactive(
            setup,
            pad_row(grow(), GIT_LOG_COMMIT_ROW_HEIGHT_PX, 6.0, 6.0, 5.0),
            paint_box(Color::TRANSPARENT, colors.text_dim, fs.xs()).with_corner_radii(Corners::all(Px(LOG_RADIUS_ROW))),
            VariantSet::new().with_rule(StateMask::HOVER, ov_bg(colors.hover_row)),
            CursorIcon::Pointer,
            None,
        )?,
        ref_pill_head: ref_pill_style(setup, pill_head_bg, pill_head_border, colors.text_body)?,
        ref_pill_local: ref_pill_style(setup, pill_bg, pill_border, colors.text_body)?,
        ref_pill_remote: ref_pill_style(setup, pill_bg, pill_border, colors.text_muted)?,
        ref_pill_tag: ref_pill_style(setup, pill_bg, pill_border, colors.text_body)?,
        ref_pill_overflow: ref_pill_style(setup, pill_bg, pill_border, colors.text_muted)?,
        parent_link: interactive(
            setup,
            row(Sizing::FitContent, fixed(18.0), pad_lr(4.0, 4.0), AlignItems::Center),
            paint_box(Color::TRANSPARENT, colors.accent, FONT_STATUS).with_corner_radii(Corners::all(Px(4.0))),
            VariantSet::new().with_rule(StateMask::HOVER, ov_bg_fg(colors.hover_row, colors.text_body)),
            CursorIcon::Pointer,
            Some(TransitionSpec::micro()),
        )?,
        visually_hidden: container(
            setup,
            column(fixed(0.0), fixed(0.0), no_padding(), AlignItems::Stretch).with_overflow(clip),
            Color::TRANSPARENT,
            colors.text_dim,
            FONT_STATUS,
        )?,
        header_tab: header_tab_style(setup, colors, false)?,
        header_tab_active: header_tab_style(setup, colors, true)?,
    })
}

fn interactive_log_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let selected_bg = if is_dark(colors.card) { Color::from_rgba8_unpremultiplied(0x2E, 0x43, 0x6E, 0xFF) } else { colors.active_row };
    let (base_bg, hover_bg) = if selected { (selected_bg, selected_bg) } else { (Color::TRANSPARENT, colors.hover_row) };
    interactive(
        setup,
        pad_row(grow(), GIT_LOG_COMMIT_ROW_HEIGHT_PX, 6.0, 8.0, 6.0).with_overflow(clip_all()),
        paint_box(base_bg, colors.text_body, tokens::font_scale().sm()).with_corner_radii(Corners::all(Px(LOG_RADIUS_ROW))),
        hover_active(ov_bg(hover_bg), Some(ov_bg(colors.active_row))),
        CursorIcon::Pointer,
        Some(TransitionSpec::micro()),
    )
}

fn chip_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (bg, fg, h_bg, h_fg) = if active {
        (kpui::kit::with_alpha(colors.accent, 0.14), colors.accent, kpui::kit::with_alpha(colors.accent, 0.20), colors.accent)
    } else {
        (Color::TRANSPARENT, colors.text_muted, colors.hover_row, colors.text_body)
    };
    interactive(
        setup,
        row(Sizing::FitContent, fixed(24.0), pad_lr(8.0, 8.0), AlignItems::Center).with_gap(Px(4.0)),
        paint_box(bg, fg, tokens::font_scale().xs()).with_corner_radii(Corners::all(Px(LOG_RADIUS_ROW))),
        hover_active(ov_bg_fg(h_bg, h_fg), Some(ov_bg(colors.active_row))),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )
}

fn ref_pill_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fill: Color,
    border: Color,
    ink: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(Sizing::FitContent, fixed(18.0), pad_lr(5.0, 6.0), AlignItems::Center).with_gap(Px(3.0)))
            .with_paint(paint_card(fill, ink, border, Edges::all(Px(1.0)), Px(4.0), Px(11.0)))
            .with_variants(VariantSet::new().with_rule(StateMask::HOVER, ov_bg(kpui::kit::with_alpha(ink, 0.14)))),
    )
}

fn lane_dot_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(fixed(7.0), fixed(7.0), no_padding(), AlignItems::Center))
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(color)).with_corner_radii(Corners::all(Px(3.5)))),
    )
}

fn header_tab_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let (underline, border, fg) = if active {
        (3.0, colors.accent, colors.text_body)
    } else {
        (0.0, Color::TRANSPARENT, colors.text_muted)
    };
    let layout: LayoutStyle = row(Sizing::FitContent, fixed(tokens::DOCK_TAB_HEIGHT), pad_lr(10.0, 10.0), AlignItems::Center);
    interactive(
        setup,
        layout,
        paint_box(Color::TRANSPARENT, fg, FONT_STATUS)
            .with_border_color(ColorVal::literal(border))
            .with_border_widths(bottom_line(underline)),
        VariantSet::new().with_rule(StateMask::HOVER, ov_fg(colors.text_body)),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )
}
