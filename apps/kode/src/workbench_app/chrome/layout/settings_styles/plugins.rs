// @author kongweiguang
#![deny(unsafe_code)]

//! Header, inline search, master list, and icon-tile styles for Settings -> Plugins.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec,
    ValueState, VariantSet,
};
use kpui::style::{
    AlignItems, JustifyContent, Overflow, OverflowAxes, PaintOverride, PaintStyle,
};
use kpui::types::{Color, Corners, FontWeight, StateMask};

use super::super::super::tokens::{self, CONTROL_GAP, FONT_STATUS};
use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::forms::{nowrap_text, ui_font, wrap_text};
use super::plugins_detail::{ellipsis_text, register_detail_and_popover};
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
pub(super) fn register_plugin_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<PluginPageStyles, RegisterError> {
    let font_px = ui_font(metrics);
    let meta_px = Px((font_px.0 - 1.5).max(10.5));
    let clip = OverflowAxes::all(Overflow::Clip);

    let (header_bar, header_left, header_right) =
        register_plugin_header(setup, colors, font_px, clip)?;
    let (search_box, search_box_active, search_text_wrap, funnel_btn, funnel_btn_active) =
        register_plugin_search(setup, colors, font_px, clip)?;
    let (gear_btn, gear_btn_open) = register_gear_buttons(setup, colors, font_px, clip)?;
    let m = register_master_layout(setup, colors, font_px, meta_px, clip)?;
    let (row_card, row_card_selected) = register_plugin_rows(setup, colors, font_px, clip)?;
    let tile_styles = register_icon_tiles(setup, clip)?;
    let d = register_detail_and_popover(setup, colors, font_px, meta_px, clip)?;

    Ok(PluginPageStyles {
        header_bar,
        header_left,
        header_right,
        search_box,
        search_box_active,
        search_text_wrap,
        funnel_btn,
        funnel_btn_active,
        gear_btn,
        gear_btn_open,
        split_row: m.split_row,
        master_col: m.master_col,
        master_scroll: m.master_scroll,
        group_header: m.group_header,
        group_title: nowrap_text(setup, colors.text_body, font_px, FontWeight::BOLD)?,
        group_toggle: m.group_toggle,
        row_pad: m.row_pad,
        row_card,
        row_card_selected,
        row_text_col: m.row_text_col,
        row_title: ellipsis_text(setup, colors.text_body, font_px, FontWeight::BOLD)?,
        row_meta: ellipsis_text(setup, colors.text_dim, meta_px, FontWeight::NORMAL)?,
        row_error: wrap_text(setup, colors.err, meta_px, FontWeight::NORMAL)?,
        tile_styles,
        tile_icon: intern(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(Color::WHITE))
                    .with_font_size(Px(18.0)),
            ),
        )?,
        detail_col: d.detail_col,
        detail_header: d.detail_header,
        detail_title: d.detail_title,
        detail_author: d.detail_author,
        detail_actions: d.detail_actions,
        tab_bar: d.tab_bar,
        tab: d.tab,
        tab_active: d.tab_active,
        detail_body: d.detail_body,
        detail_heading: d.detail_heading,
        detail_text: d.detail_text,
        detail_meta_row: d.detail_meta_row,
        popover_card: d.popover_card,
        popover_item: d.popover_item,
    })
}

struct MasterLayoutSet {
    split_row: StyleId,
    master_col: StyleId,
    master_scroll: StyleId,
    group_header: StyleId,
    group_toggle: StyleId,
    row_pad: StyleId,
    row_text_col: StyleId,
}

fn register_master_layout(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    meta_px: Px,
    clip: OverflowAxes,
) -> Result<MasterLayoutSet, RegisterError> {
    let sp = tokens::spacing();
    let split_row = container(
        setup,
        row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        colors.card,
        colors.text_body,
        font_px,
    )?;
    let master_col = container(
        setup,
        column(Sizing::Percent(0.42), grow_min_zero(), no_padding(), AlignItems::Stretch)
            .with_overflow(clip),
        colors.card,
        colors.text_body,
        font_px,
    )?;
    let master_scroll = container(
        setup,
        column(grow(), grow_min_zero(), Edges::new(Px(6.0), Px(0.0), Px(10.0), Px(0.0)), AlignItems::Stretch)
            .with_gap(Px(2.0))
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let group_header = container(
        setup,
        row(grow(), fixed(28.0), Edges::new(Px(4.0), Px(10.0), Px(2.0), Px(12.0)), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(sp.s6())
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let row_pad = container(
        setup,
        row(grow(), Sizing::FitContent, Edges::new(Px(1.0), Px(8.0), Px(1.0), Px(8.0)), AlignItems::Stretch),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let row_text_col = container(
        setup,
        column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch)
            .with_gap(Px(1.0))
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    Ok(MasterLayoutSet {
        split_row,
        master_col,
        master_scroll,
        group_header,
        group_toggle: register_group_toggle(setup, colors, meta_px)?,
        row_pad,
        row_text_col,
    })
}

fn register_group_toggle(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    meta_px: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(Sizing::FitContent, fixed(22.0), Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(4.0)), AlignItems::Center)
                    .with_gap(Px(3.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(tokens::radii().sm()))
                    .with_font_size(meta_px),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.list_hover))
                    .with_foreground(ColorVal::literal(colors.text_body)),
            ))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

fn register_plugin_header(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    clip: OverflowAxes,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let header_bar = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(40.0),
                    Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(12.0)),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::SpaceBetween)
                .with_gap(Px(8.0))
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.card))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))
                    .with_font_size(font_px),
            ),
    )?;
    let header_left = container(
        setup,
        row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center)
            .with_gap(Px(10.0)),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let header_right = container(
        setup,
        row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center)
            .with_gap(Px(6.0)),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    Ok((header_bar, header_left, header_right))
}

fn register_plugin_search(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    clip: OverflowAxes,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let rad = tokens::radii();
    let search_layout = row(
        Sizing::MinMax {
            min: Px(140.0),
            max: Px(270.0),
        },
        fixed(26.0),
        Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(8.0)),
        AlignItems::Center,
    )
    .with_gap(CONTROL_GAP)
    .with_overflow(clip);
    let make_box = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, border| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(search_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.input_bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(rad.md()))
                        .with_font_size(font_px),
                )
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )
    };
    let search_text_wrap = container(
        setup,
        row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center)
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let make_funnel = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, active| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(fixed(20.0), fixed(20.0), no_padding(), AlignItems::Center)
                        .with_justify_content(JustifyContent::Center),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(if active {
                            colors.accent_soft
                        } else {
                            Color::TRANSPARENT
                        }))
                        .with_foreground(ColorVal::literal(if active {
                            colors.accent
                        } else {
                            colors.text_muted
                        }))
                        .with_corner_radii(Corners::all(rad.sm()))
                        .with_font_size(FONT_STATUS),
                )
                .with_variants(VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new().with_background(ColorVal::literal(colors.list_hover)),
                ))
                .with_cursor(CursorIcon::Pointer),
        )
    };
    Ok((
        make_box(setup, colors.input_border)?,
        make_box(setup, colors.accent)?,
        search_text_wrap,
        make_funnel(setup, false)?,
        make_funnel(setup, true)?,
    ))
}

fn register_gear_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    clip: OverflowAxes,
) -> Result<(StyleId, StyleId), RegisterError> {
    let make = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, open| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(fixed(26.0), fixed(26.0), no_padding(), AlignItems::Center)
                        .with_justify_content(JustifyContent::Center)
                        .with_overflow(clip),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(if open {
                            colors.active_row
                        } else {
                            Color::TRANSPARENT
                        }))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_corner_radii(Corners::all(tokens::radii().sm()))
                        .with_font_size(font_px),
                )
                .with_variants(VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new().with_background(ColorVal::literal(colors.active_row)),
                ))
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )
    };
    Ok((make(setup, false)?, make(setup, true)?))
}

fn register_plugin_rows(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    clip: OverflowAxes,
) -> Result<(StyleId, StyleId), RegisterError> {
    let dark = is_dark(colors.card);
    let sel_bg = kpui::kit::mix(colors.accent_fill, colors.card, if dark { 0.28 } else { 0.14 });
    let make = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, selected| {
        let base_bg = if selected { sel_bg } else { Color::TRANSPARENT };
        let hover_bg = if selected { sel_bg } else { colors.list_hover };
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        Sizing::FitContent,
                        Edges::new(Px(7.0), Px(10.0), Px(7.0), Px(10.0)),
                        AlignItems::Center,
                    )
                    .with_gap(Px(10.0))
                    .with_overflow(clip),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(base_bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_corner_radii(Corners::all(Px(6.0)))
                        .with_font_size(font_px),
                )
                .with_variants(VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new().with_background(ColorVal::literal(hover_bg)),
                ))
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )
    };
    Ok((make(setup, false)?, make(setup, true)?))
}

fn register_icon_tiles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    clip: OverflowAxes,
) -> Result<[StyleId; PLUGIN_TILE_COUNT], RegisterError> {
    let palette = [
        Color::from_rgba8_premul(0xE0, 0x46, 0x64, 0xFF),
        Color::from_rgba8_premul(0x35, 0x74, 0xF0, 0xFF),
        Color::from_rgba8_premul(0x21, 0x9E, 0x6A, 0xFF),
        Color::from_rgba8_premul(0xD9, 0x82, 0x2B, 0xFF),
        Color::from_rgba8_premul(0x7B, 0x5C, 0xE6, 0xFF),
        Color::from_rgba8_premul(0x18, 0x9D, 0xB8, 0xFF),
    ];
    let mut out = [StyleId::DEFAULT; PLUGIN_TILE_COUNT];
    for (idx, bg) in palette.into_iter().enumerate() {
        out[idx] = intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(fixed(32.0), fixed(32.0), no_padding(), AlignItems::Center)
                        .with_justify_content(JustifyContent::Center)
                        .with_overflow(clip),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(bg))
                        .with_foreground(ColorVal::literal(Color::WHITE))
                        .with_corner_radii(Corners::all(Px(7.0))),
                ),
        )?;
    }
    Ok(out)
}

fn is_dark(bg: Color) -> bool {
    let [r, g, b, _] = bg.to_rgba8_premul();
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b) < 128.0
}
