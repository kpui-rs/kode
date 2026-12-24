// @author kongweiguang

//! Modal, Settings, menu, and button style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Edges, Px, Sizing, StyleId, ValueState};
use kpui::style::AlignItems;
use kpui::types::Color;

use super::super::{
    card, centered, column, container, fixed, grow, grow_max, grow_min_zero, no_padding, padding,
    row,
};
use super::ControlStyles;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgba};

type StyleTuple3 = (StyleId, StyleId, StyleId);
type StyleTuple4 = (StyleId, StyleId, StyleId, StyleId);
type StyleTuple5 = (StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers Settings, overlay, and button styles in bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ControlStyles, RegisterError> {
    let (settings_card, settings_nav, settings_body, settings_main) =
        register_settings(setup, colors)?;
    let (scrim, dialog, menu) = register_overlays(setup, colors)?;
    let (button, button_primary, icon_button, window_button, badge) =
        register_buttons(setup, colors)?;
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
        icon_button,
        window_button,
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

/// Registers secondary, primary, icon, window, and project-badge controls.
fn register_buttons(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    Ok((
        card(
            setup,
            row(
                Sizing::FitContent,
                fixed(27.0),
                Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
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
                Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
                AlignItems::Center,
            ),
            colors.accent_fill,
            Color::WHITE,
            Px(12.0),
            colors.accent_fill,
            Px(6.0),
        )?,
        card(
            setup,
            row(fixed(26.0), fixed(26.0), no_padding(), AlignItems::Center),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(13.0),
            Color::TRANSPARENT,
            Px(6.0),
        )?,
        container(
            setup,
            row(fixed(46.0), fixed(40.0), no_padding(), AlignItems::Center),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(13.0),
        )?,
        card(
            setup,
            row(fixed(18.0), fixed(18.0), no_padding(), AlignItems::Center),
            colors.accent_fill,
            Color::WHITE,
            Px(10.5),
            colors.accent_fill,
            Px(5.0),
        )?,
    ))
}
