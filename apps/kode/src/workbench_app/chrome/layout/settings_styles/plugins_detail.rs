// @author kongweiguang
#![deny(unsafe_code)]

//! Detail-pane, underline tab, and gear popover styles for Settings -> Plugins.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId,
    TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{
    AlignItems, Elevation, Overflow, OverflowAxes, PaintOverride, PaintStyle, TextOverflow,
    WhiteSpace,
};
use kpui::types::{Color, Corners, FontWeight, StateMask};

use super::super::super::tokens;
use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::forms::{nowrap_text, wrap_text};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Bundled detail-pane, tab-bar, and gear-popover style handles.
pub(super) struct DetailStyleSet {
    pub(super) detail_col: StyleId,
    pub(super) detail_header: StyleId,
    pub(super) detail_title: StyleId,
    pub(super) detail_author: StyleId,
    pub(super) detail_actions: StyleId,
    pub(super) tab_bar: StyleId,
    pub(super) tab: StyleId,
    pub(super) tab_active: StyleId,
    pub(super) detail_body: StyleId,
    pub(super) detail_heading: StyleId,
    pub(super) detail_text: StyleId,
    pub(super) detail_meta_row: StyleId,
    pub(super) popover_card: StyleId,
    pub(super) popover_item: StyleId,
}

/// Registers detail pane, `Overview`/`Additional Info` underline tabs, and gear popover styles.
pub(super) fn register_detail_and_popover(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    meta_px: Px,
    clip: OverflowAxes,
) -> Result<DetailStyleSet, RegisterError> {
    let (detail_col, detail_header, detail_actions, tab_bar, detail_body, detail_meta_row) =
        register_detail_containers(setup, colors, font_px, meta_px, clip)?;
    let (popover_card, popover_item) = register_popover_styles(setup, colors, font_px, clip)?;
    Ok(DetailStyleSet {
        detail_col,
        detail_header,
        detail_title: wrap_text(setup, colors.text_body, Px(font_px.0 + 6.0), FontWeight::BOLD)?,
        detail_author: nowrap_text(setup, colors.text_muted, font_px, FontWeight::NORMAL)?,
        detail_actions,
        tab_bar,
        tab: make_tab(setup, colors, font_px, clip, false)?,
        tab_active: make_tab(setup, colors, font_px, clip, true)?,
        detail_body,
        detail_heading: nowrap_text(setup, colors.text_body, Px(font_px.0 + 1.5), FontWeight::BOLD)?,
        detail_text: wrap_text(setup, colors.text_body, font_px, FontWeight::NORMAL)?,
        detail_meta_row,
        popover_card,
        popover_item,
    })
}

type DetailContainers = (StyleId, StyleId, StyleId, StyleId, StyleId, StyleId);

fn register_detail_containers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    meta_px: Px,
    clip: OverflowAxes,
) -> Result<DetailContainers, RegisterError> {
    let detail_col = container(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        colors.card,
        colors.text_body,
        font_px,
    )?;
    let detail_header = container(
        setup,
        column(grow(), Sizing::FitContent, Edges::new(Px(16.0), Px(20.0), Px(10.0), Px(20.0)), AlignItems::Stretch)
            .with_gap(Px(6.0))
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let detail_actions = container(
        setup,
        row(grow(), Sizing::FitContent, Edges::new(Px(4.0), Px(0.0), Px(0.0), Px(0.0)), AlignItems::Center)
            .with_gap(Px(10.0)),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let tab_bar = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(grow(), fixed(32.0), Edges::new(Px(0.0), Px(20.0), Px(0.0), Px(20.0)), AlignItems::Stretch)
                    .with_gap(Px(18.0))
                    .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))
                    .with_font_size(font_px),
            ),
    )?;
    let detail_body = container(
        setup,
        column(grow(), grow_min_zero(), Edges::new(Px(14.0), Px(20.0), Px(14.0), Px(20.0)), AlignItems::Stretch)
            .with_gap(Px(10.0))
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let detail_meta_row = container(
        setup,
        row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center)
            .with_gap(Px(8.0))
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_muted,
        meta_px,
    )?;
    Ok((detail_col, detail_header, detail_actions, tab_bar, detail_body, detail_meta_row))
}

fn make_tab(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    clip: OverflowAxes,
    active: bool,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(Sizing::FitContent, grow(), no_padding(), AlignItems::Center)
                    .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(if active {
                        colors.text_body
                    } else {
                        colors.text_muted
                    }))
                    .with_border_color(ColorVal::literal(if active {
                        colors.accent_fill
                    } else {
                        Color::TRANSPARENT
                    }))
                    .with_border_widths(Edges::new(
                        Px(0.0),
                        Px(0.0),
                        Px(if active { 2.0 } else { 0.0 }),
                        Px(0.0),
                    ))
                    .with_font_size(font_px)
                    .with_font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    }),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new().with_foreground(ColorVal::literal(colors.text_body)),
            ))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

fn register_popover_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    clip: OverflowAxes,
) -> Result<(StyleId, StyleId), RegisterError> {
    let rad = tokens::radii();
    let popover_card = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(fixed(210.0), Sizing::FitContent, Edges::all(Px(4.0)), AlignItems::Stretch)
                    .with_gap(Px(2.0))
                    .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.popup))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_elevation(Elevation::Medium)
                    .with_font_size(font_px),
            ),
    )?;
    let popover_item = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(26.0),
                    Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                    AlignItems::Center,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(rad.sm()))
                    .with_font_size(font_px),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.accent_fill))
                    .with_foreground(ColorVal::literal(Color::WHITE)),
            ))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    Ok((popover_card, popover_item))
}

/// Registers single-line ellipsized text style for plugin rows.
pub(super) fn ellipsis_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: Color,
    font_size: Px,
    weight: FontWeight,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(grow_min_zero())
                    .with_height(Sizing::FitContent)
                    .with_overflow(OverflowAxes::all(Overflow::Clip))
                    .with_text_overflow(TextOverflow::Ellipsis),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(fg))
                    .with_font_size(font_size)
                    .with_font_weight(weight)
                    .with_white_space(WhiteSpace::NoWrap),
            ),
    )
}
