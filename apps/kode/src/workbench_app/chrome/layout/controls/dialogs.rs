// @author kongweiguang

//! Overlay, dialog, and elevated card style registration helpers.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, Overflow, OverflowAxes};
use kpui::types::{Color, Corners};

use super::super::super::tokens::{self, DIALOG_MAX_H, MENU_MAX_W, MENU_MIN_W, TIGHT_GAP};
use super::super::super::{centered, column, container, grow, grow_max, padding};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Maximum width for the unified Quick Open / Command Palette modal card.
const QUICK_OPEN_DIALOG_MAX_W: f32 = 640.0;
/// Maximum width for wide confirmation and preview modal dialogs such as Unstash Changes.
const WIDE_DIALOG_MAX_W: f32 = 560.0;

/// Style handles returned for overlay scrims, standard dialogs, wide dialogs, Quick Open, and menus.
pub(super) struct OverlayStyles {
    pub(super) scrim: StyleId,
    pub(super) dialog: StyleId,
    pub(super) wide_dialog: StyleId,
    pub(super) quick_open_dialog: StyleId,
    pub(super) menu: StyleId,
}

/// Registers full-viewport scrims, 420px/560px dialogs, 640px Quick Open cards, and menus.
pub(super) fn register_overlays(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<OverlayStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    Ok(OverlayStyles {
        scrim: container(
            setup,
            centered(column(
                grow(),
                grow(),
                padding(sp.s12().0),
                AlignItems::Center,
            )),
            kpui::kit::with_alpha(Color::BLACK, 120.0 / 255.0),
            colors.text_body,
            fs.base(),
        )?,
        dialog: register_dialog_card(setup, colors, 420.0)?,
        wide_dialog: register_dialog_card(setup, colors, WIDE_DIALOG_MAX_W)?,
        quick_open_dialog: register_dialog_card(setup, colors, QUICK_OPEN_DIALOG_MAX_W)?,
        menu: elevated_card(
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
    })
}

/// Registers a clamped modal dialog card with the specified maximum width in logical pixels.
fn register_dialog_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    max_width_px: f32,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    elevated_card(
        setup,
        column(
            grow_max(max_width_px),
            Sizing::MinMax {
                min: Px(0.0),
                max: DIALOG_MAX_H,
            },
            padding(18.0),
            AlignItems::Stretch,
        )
        .with_gap(sp.s12())
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        colors.popup,
        colors.text_body,
        fs.base(),
        colors.popup_border,
        rad.xl(),
        kpui::style::Elevation::Modal,
    )
}

/// Registers a rounded bordered card carrying a live GPU `Elevation` drop shadow.
#[allow(
    clippy::too_many_arguments,
    reason = "Mirrors chrome::card with an explicit Elevation token for shadow.hlsl"
)]
pub(super) fn elevated_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    bg: Color,
    fg: Color,
    font_size: Px,
    border: Color,
    radius: Px,
    elevation: kpui::style::Elevation,
) -> Result<StyleId, RegisterError> {
    let entry = StyleEntry::new().with_layout(layout).with_paint(
        PaintStyle::new()
            .with_background(ColorVal::literal(bg))
            .with_foreground(ColorVal::literal(fg))
            .with_font_size(font_size)
            .with_border_color(ColorVal::literal(border))
            .with_border_widths(Edges::all(Px(1.0)))
            .with_corner_radii(Corners::all(radius))
            .with_elevation(elevation),
    );
    setup
        .intern_style(entry)
        .map_err(|_| RegisterError::RegistryFull)
}
