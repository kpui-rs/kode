// @author kongweiguang

//! Modal, Settings, menu, and button style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, Edges, Px, Sizing, StyleEntry, StyleId, ValueState};
use kpui::style::{AlignItems, JustifyContent, PaintOverride, PaintStyle, VariantSet};
use kpui::types::{Color, Corners, StateMask};

use super::super::{
    card, centered, column, container, fixed, grow, grow_max, grow_min_zero, intern, no_padding,
    padding, row,
};
use super::{BUTTON_WIDTH_TIERS, ControlStyles};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgba};

type StyleTuple3 = (StyleId, StyleId, StyleId);
type StyleTuple4 = (StyleId, StyleId, StyleId, StyleId);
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
    let (settings_card, settings_nav, settings_body, settings_main) =
        register_settings(setup, colors)?;
    let (scrim, dialog, menu) = register_overlays(setup, colors)?;
    let (
        button,
        button_primary,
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
        settings_card,
        settings_nav,
        settings_body,
        settings_main,
        dialog,
        menu,
        button,
        button_primary,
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

/// Registers the max-900x600 Settings card and its clamped navigation/content regions.
fn register_settings(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple4, RegisterError> {
    let nav_width = Sizing::Grow {
        weight: 1.0,
        min: Some(Px(120.0)),
        max: Some(Px(212.0)),
    };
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
            column(nav_width, grow(), padding(8.0), AlignItems::Stretch).with_gap(Px(4.0)),
            colors.dock,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            row(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.popup,
            colors.text_body,
            Px(13.0),
        )?,
        container(
            setup,
            column(grow(), grow_min_zero(), padding(12.0), AlignItems::Stretch).with_gap(Px(8.0)),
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

/// Registers secondary, primary, icon, window (with red close hover), menu, and badge controls.
fn register_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple8, RegisterError> {
    let (button, button_primary, icon_button, header_icon_button) =
        register_action_buttons(setup, colors)?;
    let (window_button, window_close_button, menu_item, badge) =
        register_chrome_buttons(setup, colors)?;
    Ok((
        button,
        button_primary,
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
) -> Result<StyleTuple4, RegisterError> {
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
        card(
            setup,
            row(
                Sizing::FitContent,
                fixed(27.0),
                Edges::new(Px(0.0), Px(16.0), Px(0.0), Px(12.0)),
                AlignItems::Center,
            ),
            colors.accent_fill,
            Color::WHITE,
            Px(12.0),
            colors.accent_fill,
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
