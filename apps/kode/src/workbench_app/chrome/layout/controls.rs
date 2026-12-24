// @author kongweiguang

//! Modal, Settings, menu, and button style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, DisplayMode, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId,
    ValueState,
};
use kpui::style::{AlignItems, JustifyContent, PaintOverride, PaintStyle, VariantSet};
use kpui::types::{Color, Corners, StateMask};

use super::super::{
    card, centered, column, container, fixed, grow, grow_max, grow_min_zero, intern, no_padding,
    padding, row,
};
use super::{BUTTON_WIDTH_TIERS, ControlStyles};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgba};

type StyleTuple2 = (StyleId, StyleId);
type StyleTuple3 = (StyleId, StyleId, StyleId);
type StyleTuple4 = (StyleId, StyleId, StyleId, StyleId);
type StyleTuple7 = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);

type StyleTuple8 = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);

/// Registers Settings, overlay, and button styles in bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ControlStyles, RegisterError> {
    let (settings_card, settings_body) = register_settings(setup, colors)?;
    let (scrim, dialog, menu) = register_overlays(setup, colors)?;
    let (
        popup_scrim,
        popup_anchor_menu,
        popup_anchor_project,
        popup_anchor_branch,
        popup_anchor_explorer,
        popup_anchor_tab_overflow,
        popup_anchor_stripe_left,
        popup_anchor_stripe_right,
    ) = register_popup_anchors(setup, colors)?;
    let (
        button,
        icon_button,
        header_icon_button,
        window_button,
        window_close_button,
        menu_item,
        badge,
    ) = register_buttons(setup, colors)?;
    let (button_tiers, button_primary_tiers) = register_button_tiers(setup, colors)?;
    Ok(ControlStyles {
        scrim,
        popup_scrim,
        popup_anchor_menu,
        popup_anchor_project,
        popup_anchor_branch,
        popup_anchor_explorer,
        popup_anchor_tab_overflow,
        popup_anchor_stripe_left,
        popup_anchor_stripe_right,
        settings_card,
        settings_body,
        dialog,
        menu,
        button,
        button_tiers,
        button_primary_tiers,
        icon_button,
        header_icon_button,
        window_button,
        window_close_button,
        menu_item,
        badge,
    })
}

/// Registers the max-900x600 Settings card and its flex body container.
fn register_settings(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple2, RegisterError> {
    Ok((
        card(
            setup,
            column(
                grow_max(900.0),
                grow_max(600.0),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.popup,
            colors.text_body,
            Px(13.0),
            colors.popup_border,
            Px(12.0),
        )?,
        container(
            setup,
            row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.popup,
            colors.text_body,
            Px(13.0),
        )?,
    ))
}

/// Registers full-viewport scrims and clamped close/overflow surfaces.
fn register_overlays(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple3, RegisterError> {
    Ok((
        container(
            setup,
            centered(column(grow(), grow(), padding(12.0), AlignItems::Center)),
            rgba(0, 0, 0, 120),
            colors.text_body,
            Px(13.0),
        )?,
        card(
            setup,
            column(
                grow_max(420.0),
                Sizing::MinMax {
                    min: Px(0.0),
                    max: Px(600.0),
                },
                padding(18.0),
                AlignItems::Stretch,
            )
            .with_gap(Px(12.0)),
            colors.popup,
            colors.text_body,
            Px(13.0),
            colors.popup_border,
            Px(12.0),
        )?,
        card(
            setup,
            column(
                Sizing::MinMax {
                    min: Px(180.0),
                    max: Px(296.0),
                },
                Sizing::FitContent,
                padding(6.0),
                AlignItems::Stretch,
            )
            .with_gap(Px(2.0)),
            colors.popup,
            colors.text_body,
            Px(12.0),
            colors.popup_border,
            Px(8.0),
        )?,
    ))
}

/// Registers the transparent top-left scrim and quantized anchor styles for menus.
fn register_popup_anchors(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple8, RegisterError> {
    let popup_scrim = container(
        setup,
        LayoutStyle::new()
            .with_display(DisplayMode::Stack)
            .with_width(grow())
            .with_height(grow())
            .with_padding(no_padding())
            .with_align_items(AlignItems::Start)
            .with_justify_content(JustifyContent::Start),
        Color::TRANSPARENT,
        colors.text_body,
        Px(13.0),
    )?;
    Ok((
        popup_scrim,
        anchored_menu_card(setup, colors, 6.0, 42.0)?,
        anchored_menu_card(setup, colors, 38.0, 42.0)?,
        anchored_menu_card(setup, colors, 126.0, 42.0)?,
        anchored_menu_card(setup, colors, 220.0, 74.0)?,
        right_anchor_wrapper(setup, colors, 76.0, 48.0)?,
        anchored_menu_card(setup, colors, 42.0, 42.0)?,
        right_anchor_wrapper(setup, colors, 42.0, 42.0)?,
    ))
}

/// Builds a popup card offset from the top-left corner via `DisplayMode::Stack` margins.
fn anchored_menu_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    left_px: f32,
    top_px: f32,
) -> Result<StyleId, RegisterError> {
    card(
        setup,
        column(
            Sizing::MinMax {
                min: Px(180.0),
                max: Px(296.0),
            },
            Sizing::FitContent,
            padding(6.0),
            AlignItems::Stretch,
        )
        .with_gap(Px(2.0))
        .with_margin(Edges::new(Px(top_px), Px(0.0), Px(0.0), Px(left_px))),
        colors.popup,
        colors.text_body,
        Px(12.0),
        colors.popup_border,
        Px(8.0),
    )
}

/// Builds a transparent full-viewport wrapper aligned to the right edge at any window width.
fn right_anchor_wrapper(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    top_px: f32,
    right_px: f32,
) -> Result<StyleId, RegisterError> {
    container(
        setup,
        column(
            grow(),
            grow(),
            Edges::new(Px(top_px), Px(right_px), Px(0.0), Px(0.0)),
            AlignItems::End,
        )
        .with_justify_content(JustifyContent::Start),
        Color::TRANSPARENT,
        colors.text_body,
        Px(13.0),
    )
}

/// Registers secondary, icon, window (with red close hover), menu, and badge controls.
fn register_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple7, RegisterError> {
    let (button, icon_button, header_icon_button) = register_action_buttons(setup, colors)?;
    let (window_button, window_close_button, menu_item, badge) =
        register_chrome_buttons(setup, colors)?;
    Ok((
        button,
        icon_button,
        header_icon_button,
        window_button,
        window_close_button,
        menu_item,
        badge,
    ))
}

/// Registers standard text buttons and compact icon buttons with hover highlight.
fn register_action_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple3, RegisterError> {
    Ok((
        card(
            setup,
            row(
                Sizing::FitContent,
                fixed(27.0),
                Edges::new(Px(0.0), Px(16.0), Px(0.0), Px(12.0)),
                AlignItems::Center,
            ),
            Color::TRANSPARENT,
            colors.text_body,
            Px(12.0),
            colors.input_border,
            Px(6.0),
        )?,
        hover_icon_style(setup, 26.0, 6.0, 13.0, colors)?,
        hover_icon_style(setup, 22.0, 5.0, 12.0, colors)?,
    ))
}

/// Registers fixed-width pill tiers so CJK button labels never clip on DirectWrite advances.
fn register_button_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<([StyleId; 6], [StyleId; 6]), RegisterError> {
    let mut secondary = [StyleId::DEFAULT; 6];
    let mut primary = [StyleId::DEFAULT; 6];
    for (index, width) in BUTTON_WIDTH_TIERS.iter().enumerate() {
        let layout = row(
            fixed(*width),
            fixed(27.0),
            Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            AlignItems::Center,
        );
        secondary[index] = card(
            setup,
            layout,
            Color::TRANSPARENT,
            colors.text_body,
            Px(12.0),
            colors.input_border,
            Px(6.0),
        )?;
        primary[index] = card(
            setup,
            layout,
            colors.accent_fill,
            Color::WHITE,
            Px(12.0),
            colors.accent_fill,
            Px(6.0),
        )?;
    }
    Ok((secondary, primary))
}

/// Registers window caption controls (with red close hover), popup rows, and project badge.
fn register_chrome_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple4, RegisterError> {
    let close_hover = rgba(0xC4, 0x2B, 0x1C, 255);
    let close_variants = VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new()
            .with_background(ColorVal::literal(close_hover))
            .with_foreground(ColorVal::literal(Color::WHITE)),
    );
    Ok((
        hover_box_style(setup, 46.0, 40.0, colors.active_row, colors.text_muted)?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(fixed(46.0), fixed(40.0), no_padding(), AlignItems::Center)
                        .with_justify_content(JustifyContent::Center),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_font_size(Px(13.0)),
                )
                .with_variants(close_variants),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        fixed(28.0),
                        Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                        AlignItems::Center,
                    )
                    .with_gap(Px(8.0)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_corner_radii(Corners::all(Px(6.0)))
                        .with_font_size(Px(12.0)),
                )
                .with_variants(hover_bg_variant(colors.active_row)),
        )?,
        card(
            setup,
            row(fixed(18.0), fixed(18.0), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
            colors.accent_fill,
            Color::WHITE,
            Px(10.5),
            colors.accent_fill,
            Px(5.0),
        )?,
    ))
}

/// Builds a square icon button style with a subtle hover fill.
fn hover_icon_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    side: f32,
    radius: f32,
    font_size: f32,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(side), fixed(side), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(Px(radius)))
                    .with_font_size(Px(font_size)),
            )
            .with_variants(hover_bg_variant(colors.active_row)),
    )
}

/// Builds a flat rectangular control style with a subtle hover background fill.
fn hover_box_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    width: f32,
    height: f32,
    hover_bg: Color,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(width),
                    fixed(height),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(foreground))
                    .with_font_size(Px(13.0)),
            )
            .with_variants(hover_bg_variant(hover_bg)),
    )
}

/// Builds a single hover-background override set.
fn hover_bg_variant(color: Color) -> VariantSet {
    VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new().with_background(ColorVal::literal(color)),
    )
}
