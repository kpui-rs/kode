// @author kongweiguang

//! Modal, Settings, popup-anchor, and button style registration.

mod buttons;

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, DisplayMode, Edges, LayoutStyle, Px, Sizing, StyleId, ValueState};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::Color;

use super::super::tokens::{self, DIALOG_MAX_H, MENU_MAX_W, MENU_MIN_W, TIGHT_GAP};
use super::super::{centered, column, container, grow, grow_max, grow_min_zero, padding, row};
use super::ControlStyles;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

type StyleTuple2 = (StyleId, StyleId);
type StyleTuple3 = (StyleId, StyleId, StyleId);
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
    let toast_card = register_toast_card(setup, colors)?;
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
        window_button_min,
        window_button_max,
        window_close_button,
        menu_item,
        badge,
    ) = buttons::register_buttons(setup, colors)?;
    let (button_tiers, button_primary_tiers) = buttons::register_button_tiers(setup, colors)?;
    let toast_anchor = bottom_right_anchor_wrapper(setup, colors, 38.0, 12.0)?;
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
        toast_anchor,
        toast_card,
        settings_card,
        settings_body,
        dialog,
        menu,
        button,
        button_tiers,
        button_primary_tiers,
        icon_button,
        header_icon_button,
        window_button_min,
        window_button_max,
        window_close_button,
        menu_item,
        badge,
    })
}

/// Registers the clamped `800x560` Settings card and its flex body container with strict clipping.
fn register_settings(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple2, RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip);
    Ok((
        elevated_card(
            setup,
            column(
                grow_max(800.0),
                grow_max(560.0),
                Edges::all(Px(0.0)),
                AlignItems::Stretch,
            )
            .with_overflow(clip),
            colors.popup,
            colors.text_body,
            fs.base(),
            colors.popup_border,
            rad.xl(),
            kpui::style::Elevation::Modal,
        )?,
        container(
            setup,
            row(
                grow(),
                grow_min_zero(),
                Edges::all(Px(0.0)),
                AlignItems::Stretch,
            )
            .with_overflow(clip),
            colors.popup,
            colors.text_body,
            fs.base(),
        )?,
    ))
}

/// Registers full-viewport scrims and clamped close/overflow surfaces.
fn register_overlays(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple3, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    Ok((
        container(
            setup,
            centered(column(grow(), grow(), padding(sp.s12().0), AlignItems::Center)),
            kpui::kit::with_alpha(Color::BLACK, 120.0 / 255.0),
            colors.text_body,
            fs.base(),
        )?,
        elevated_card(
            setup,
            column(
                grow_max(420.0),
                Sizing::MinMax {
                    min: Px(0.0),
                    max: DIALOG_MAX_H,
                },
                padding(18.0),
                AlignItems::Stretch,
            )
            .with_gap(sp.s12()),
            colors.popup,
            colors.text_body,
            fs.base(),
            colors.popup_border,
            rad.xl(),
            kpui::style::Elevation::Modal,
        )?,
        elevated_card(
            setup,
            column(
                Sizing::MinMax {
                    min: MENU_MIN_W,
                    max: MENU_MAX_W,
                },
                Sizing::FitContent,
                padding(sp.s6().0),
                AlignItems::Stretch,
            )
            .with_gap(TIGHT_GAP),
            colors.popup,
            colors.text_body,
            fs.sm(),
            colors.popup_border,
            rad.lg(),
            kpui::style::Elevation::Medium,
        )?,
    ))
}

/// Registers a full-width toast card with generous horizontal padding and clipping.
fn register_toast_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    elevated_card(
        setup,
        column(
            grow(),
            Sizing::FitContent,
            Edges::new(sp.s8(), sp.s12(), sp.s8(), sp.s12()),
            AlignItems::Stretch,
        )
        .with_gap(TIGHT_GAP)
        .with_overflow(kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip)),
        colors.popup,
        colors.text_body,
        fs.sm(),
        colors.popup_border,
        rad.lg(),
        kpui::style::Elevation::Medium,
    )
}

/// Registers the transparent top-left scrim and quantized anchor styles for menus.
fn register_popup_anchors(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple8, RegisterError> {
    let fs = tokens::font_scale();
    let popup_scrim = container(
        setup,
        LayoutStyle::new()
            .with_display(DisplayMode::Stack)
            .with_width(grow())
            .with_height(grow())
            .with_padding(Edges::all(Px(0.0)))
            .with_align_items(AlignItems::Start)
            .with_justify_content(JustifyContent::Start),
        Color::TRANSPARENT,
        colors.text_body,
        fs.base(),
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
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    elevated_card(
        setup,
        column(
            Sizing::MinMax {
                min: MENU_MIN_W,
                max: MENU_MAX_W,
            },
            Sizing::FitContent,
            padding(sp.s6().0),
            AlignItems::Stretch,
        )
        .with_gap(TIGHT_GAP)
        .with_margin(Edges::new(Px(top_px), Px(0.0), Px(0.0), Px(left_px))),
        colors.popup,
        colors.text_body,
        fs.sm(),
        colors.popup_border,
        rad.lg(),
        kpui::style::Elevation::Medium,
    )
}

/// Registers a rounded bordered card carrying a live GPU `Elevation` drop shadow.
#[allow(
    clippy::too_many_arguments,
    reason = "Mirrors chrome::card with an explicit Elevation token for shadow.hlsl"
)]
fn elevated_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    bg: Color,
    fg: Color,
    font_size: Px,
    border: Color,
    radius: Px,
    elevation: kpui::style::Elevation,
) -> Result<StyleId, RegisterError> {
    let entry = kpui::prelude::StyleEntry::new()
        .with_layout(layout)
        .with_paint(
            kpui::prelude::PaintStyle::new()
                .with_background(kpui::prelude::ColorVal::literal(bg))
                .with_foreground(kpui::prelude::ColorVal::literal(fg))
                .with_font_size(font_size)
                .with_border_color(kpui::prelude::ColorVal::literal(border))
                .with_border_widths(Edges::all(Px(1.0)))
                .with_corner_radii(kpui::types::Corners::all(radius))
                .with_elevation(elevation),
        );
    setup
        .intern_style(entry)
        .map_err(|_| RegisterError::RegistryFull)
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
        tokens::font_scale().base(),
    )
}

/// Builds a transparent full-viewport wrapper pinning toasts to bottom-right above the statusbar.
fn bottom_right_anchor_wrapper(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    bottom_px: f32,
    right_px: f32,
) -> Result<StyleId, RegisterError> {
    container(
        setup,
        column(
            grow(),
            grow(),
            Edges::new(Px(0.0), Px(right_px), Px(bottom_px), Px(0.0)),
            AlignItems::End,
        )
        .with_justify_content(JustifyContent::End),
        Color::TRANSPARENT,
        colors.text_body,
        tokens::font_scale().base(),
    )
}
