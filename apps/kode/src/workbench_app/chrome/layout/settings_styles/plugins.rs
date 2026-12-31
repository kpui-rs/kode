// @author kongweiguang
#![deny(unsafe_code)]

//! Header, inline search, master list, icon tiles, detail pane, and gear popover styles for Settings -> Plugins.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintStyle, Px, Sizing, StyleEntry, StyleId,
    TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, Elevation, JustifyContent};
use kpui::types::{Color, Corners, FontWeight, StateMask, WhiteSpace};

use super::super::super::tokens::{self, CONTROL_GAP, FONT_STATUS};
use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::super::spec::{
    bordered, bottom_line, clip_all, edges, elevated, icon_btn, interactive, is_dark, ov_bg,
    ov_bg_fg, ov_fg, pad_lr, pad_vh, paint_box, paint_card, text_role, ui_font,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Number of distinct rounded icon-tile palettes used for plugin badges.
pub(crate) const PLUGIN_TILE_COUNT: usize = 6;

/// Two-column master-detail styles dedicated to Settings -> Plugins.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PluginPageStyles {
    pub(crate) header_bar: StyleId,
    pub(crate) header_left: StyleId,
    pub(crate) header_right: StyleId,
    pub(crate) search_box: StyleId,
    pub(crate) search_box_active: StyleId,
    pub(crate) search_text_wrap: StyleId,
    pub(crate) funnel_btn: StyleId,
    pub(crate) funnel_btn_active: StyleId,
    pub(crate) gear_btn: StyleId,
    pub(crate) gear_btn_open: StyleId,
    pub(crate) split_row: StyleId,
    pub(crate) master_col: StyleId,
    pub(crate) master_scroll: StyleId,
    pub(crate) group_header: StyleId,
    pub(crate) group_title: StyleId,
    pub(crate) group_toggle: StyleId,
    pub(crate) row_pad: StyleId,
    pub(crate) row_card: StyleId,
    pub(crate) row_card_selected: StyleId,
    pub(crate) row_text_col: StyleId,
    pub(crate) row_title: StyleId,
    pub(crate) row_meta: StyleId,
    pub(crate) row_error: StyleId,
    pub(crate) tile_styles: [StyleId; PLUGIN_TILE_COUNT],
    pub(crate) tile_icon: StyleId,
    pub(crate) detail_col: StyleId,
    pub(crate) detail_header: StyleId,
    pub(crate) detail_title: StyleId,
    pub(crate) detail_author: StyleId,
    pub(crate) detail_actions: StyleId,
    pub(crate) tab_bar: StyleId,
    pub(crate) tab: StyleId,
    pub(crate) tab_active: StyleId,
    pub(crate) detail_body: StyleId,
    pub(crate) detail_heading: StyleId,
    pub(crate) detail_text: StyleId,
    pub(crate) detail_meta_row: StyleId,
    pub(crate) popover_card: StyleId,
    pub(crate) popover_item: StyleId,
}

/// Registers every style required by the two-column Plugins master-detail page and gear popover.
#[allow(clippy::too_many_lines, reason = "Flat table registering all Settings Plugins page styles")]
pub(super) fn register_plugin_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<PluginPageStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let font_px = ui_font(metrics);
    let meta_px = Px((font_px.0 - 1.5).max(10.5));
    let clip = clip_all();
    let fg = colors.text_body;

    let header_bar = bordered(
        setup,
        row(grow(), fixed(40.0), pad_lr(12.0, 10.0), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween).with_gap(Px(8.0)).with_overflow(clip),
        colors.card, fg, colors.divider, bottom_line(1.0), Px(0.0), font_px,
    )?;
    let header_left = container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(Px(10.0)), Color::TRANSPARENT, fg, font_px)?;
    let header_right = container(setup, row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(Px(6.0)), Color::TRANSPARENT, fg, font_px)?;
    let search_l = row(Sizing::MinMax { min: Px(140.0), max: Px(270.0) }, fixed(26.0), pad_lr(8.0, 4.0), AlignItems::Center).with_gap(CONTROL_GAP).with_overflow(clip);
    let sbox = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, b| {
        intern(setup, StyleEntry::new().with_layout(search_l).with_paint(paint_card(colors.input_bg, fg, b, Edges::all(Px(1.0)), rad.md(), font_px)).with_cursor(CursorIcon::Text).with_transition(TransitionSpec::fast()))
    };
    let funnel = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, active: bool| {
        let (bg, ink) = if active { (colors.accent_soft, colors.accent) } else { (Color::TRANSPARENT, colors.text_muted) };
        icon_btn(setup, 20.0, 20.0, rad.sm(), FONT_STATUS, bg, ink, ov_bg(colors.list_hover), None, TransitionSpec::fast())
    };
    let gear = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, open: bool| {
        let bg = if open { colors.active_row } else { Color::TRANSPARENT };
        icon_btn(setup, 26.0, 26.0, rad.sm(), font_px, bg, fg, ov_bg(colors.active_row), None, TransitionSpec::fast())
    };
    let sel_bg = kpui::kit::mix(colors.accent_fill, colors.card, if is_dark(colors.card) { 0.28 } else { 0.14 });
    let prow = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, selected: bool| {
        let (bg, hbg) = if selected { (sel_bg, sel_bg) } else { (Color::TRANSPARENT, colors.list_hover) };
        interactive(
            setup,
            row(grow(), Sizing::FitContent, pad_vh(7.0, 10.0), AlignItems::Center).with_gap(Px(10.0)).with_overflow(clip),
            paint_box(bg, fg, font_px).with_corner_radii(Corners::all(Px(6.0))),
            VariantSet::new().with_rule(StateMask::HOVER, ov_bg(hbg)),
            CursorIcon::Pointer, Some(TransitionSpec::fast()),
        )
    };
    let tile_palette = [
        Color::from_rgba8_premul(0xE0, 0x46, 0x64, 0xFF),
        Color::from_rgba8_premul(0x35, 0x74, 0xF0, 0xFF),
        Color::from_rgba8_premul(0x21, 0x9E, 0x6A, 0xFF),
        Color::from_rgba8_premul(0xD9, 0x82, 0x2B, 0xFF),
        Color::from_rgba8_premul(0x7B, 0x5C, 0xE6, 0xFF),
        Color::from_rgba8_premul(0x18, 0x9D, 0xB8, 0xFF),
    ];
    let mut tile_styles = [StyleId::DEFAULT; PLUGIN_TILE_COUNT];
    for (i, bg) in tile_palette.into_iter().enumerate() {
        tile_styles[i] = intern(
            setup,
            StyleEntry::new()
                .with_layout(row(fixed(32.0), fixed(32.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center).with_overflow(clip))
                .with_paint(paint_box(bg, Color::WHITE, font_px).with_corner_radii(Corners::all(Px(7.0)))),
        )?;
    }
    let detail_tab = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, active: bool| {
        let (ink, border, bw, w) = if active { (fg, colors.accent_fill, 2.0, FontWeight::BOLD) } else { (colors.text_muted, Color::TRANSPARENT, 0.0, FontWeight::NORMAL) };
        interactive(
            setup,
            row(Sizing::FitContent, grow(), no_padding(), AlignItems::Center).with_overflow(clip),
            paint_box(Color::TRANSPARENT, ink, font_px).with_border_color(ColorVal::literal(border)).with_border_widths(bottom_line(bw)).with_font_weight(w),
            VariantSet::new().with_rule(StateMask::HOVER, ov_fg(fg)),
            CursorIcon::Pointer, Some(TransitionSpec::fast()),
        )
    };
    let group_toggle = interactive(
        setup,
        row(Sizing::FitContent, fixed(22.0), pad_lr(4.0, 4.0), AlignItems::Center).with_gap(Px(3.0)),
        paint_box(Color::TRANSPARENT, colors.text_muted, meta_px).with_corner_radii(Corners::all(rad.sm())),
        VariantSet::new().with_rule(StateMask::HOVER, ov_bg_fg(colors.list_hover, fg)),
        CursorIcon::Pointer, Some(TransitionSpec::fast()),
    )?;
    let popover_card = elevated(
        setup,
        column(fixed(210.0), Sizing::FitContent, Edges::all(Px(4.0)), AlignItems::Stretch).with_gap(Px(2.0)).with_overflow(clip),
        colors.popup, fg, colors.popup_border, rad.md(), font_px, Elevation::Medium,
    )?;
    let popover_item = interactive(
        setup,
        row(grow(), fixed(26.0), pad_lr(10.0, 10.0), AlignItems::Center).with_overflow(clip),
        paint_box(Color::TRANSPARENT, fg, font_px).with_corner_radii(Corners::all(rad.sm())),
        VariantSet::new().with_rule(StateMask::HOVER, ov_bg_fg(colors.accent_fill, Color::WHITE)),
        CursorIcon::Pointer, Some(TransitionSpec::fast()),
    )?;

    Ok(PluginPageStyles {
        header_bar, header_left, header_right,
        search_box: sbox(setup, colors.input_border)?,
        search_box_active: sbox(setup, colors.accent)?,
        search_text_wrap: container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        funnel_btn: funnel(setup, false)?,
        funnel_btn_active: funnel(setup, true)?,
        gear_btn: gear(setup, false)?,
        gear_btn_open: gear(setup, true)?,
        split_row: container(setup, row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, font_px)?,
        master_col: container(setup, column(Sizing::Percent(0.42), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, font_px)?,
        master_scroll: container(setup, column(grow(), grow_min_zero(), edges(6.0, 0.0, 10.0, 0.0), AlignItems::Stretch).with_gap(Px(2.0)).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        group_header: container(setup, row(grow(), fixed(28.0), edges(4.0, 10.0, 2.0, 12.0), AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s6()).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        group_title: text_role(setup, fg, font_px, FontWeight::BOLD, WhiteSpace::NoWrap, false)?,
        group_toggle,
        row_pad: container(setup, row(grow(), Sizing::FitContent, pad_vh(1.0, 8.0), AlignItems::Stretch), Color::TRANSPARENT, fg, font_px)?,
        row_card: prow(setup, false)?,
        row_card_selected: prow(setup, true)?,
        row_text_col: container(setup, column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_gap(Px(1.0)).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        row_title: text_role(setup, fg, font_px, FontWeight::BOLD, WhiteSpace::NoWrap, true)?,
        row_meta: text_role(setup, colors.text_dim, meta_px, FontWeight::NORMAL, WhiteSpace::NoWrap, true)?,
        row_error: text_role(setup, colors.err, meta_px, FontWeight::NORMAL, WhiteSpace::Normal, false)?,
        tile_styles,
        tile_icon: intern(setup, StyleEntry::new().with_paint(PaintStyle::new().with_foreground(ColorVal::literal(Color::WHITE)).with_font_size(Px(18.0))))?,
        detail_col: container(setup, column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, font_px)?,
        detail_header: container(setup, column(grow(), Sizing::FitContent, edges(16.0, 20.0, 10.0, 20.0), AlignItems::Stretch).with_gap(Px(6.0)).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        detail_title: text_role(setup, fg, Px(font_px.0 + 6.0), FontWeight::BOLD, WhiteSpace::Normal, false)?,
        detail_author: text_role(setup, colors.text_muted, font_px, FontWeight::NORMAL, WhiteSpace::NoWrap, false)?,
        detail_actions: container(setup, row(grow(), Sizing::FitContent, edges(4.0, 0.0, 0.0, 0.0), AlignItems::Center).with_gap(Px(10.0)), Color::TRANSPARENT, fg, font_px)?,
        tab_bar: bordered(setup, row(grow(), fixed(32.0), pad_lr(20.0, 20.0), AlignItems::Stretch).with_gap(Px(18.0)).with_overflow(clip), Color::TRANSPARENT, fg, colors.divider, bottom_line(1.0), Px(0.0), font_px)?,
        tab: detail_tab(setup, false)?,
        tab_active: detail_tab(setup, true)?,
        detail_body: container(setup, column(grow(), grow_min_zero(), pad_vh(14.0, 20.0), AlignItems::Stretch).with_gap(Px(10.0)).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        detail_heading: text_role(setup, fg, Px(font_px.0 + 1.5), FontWeight::BOLD, WhiteSpace::NoWrap, false)?,
        detail_text: text_role(setup, fg, font_px, FontWeight::NORMAL, WhiteSpace::Normal, false)?,
        detail_meta_row: container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(Px(8.0)).with_overflow(clip), Color::TRANSPARENT, colors.text_muted, meta_px)?,
        popover_card,
        popover_item,
    })
}
