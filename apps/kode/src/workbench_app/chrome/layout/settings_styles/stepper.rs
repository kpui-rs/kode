// @author kongweiguang
#![deny(unsafe_code)]

//! Compact right-aligned numeric stepper styles for Settings (e.g. Editor Font Size).

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec,
    ValueState,
};
use kpui::style::{
    AlignItems, JustifyContent, Overflow, OverflowAxes, PaintOverride, PaintStyle, VariantSet,
};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::{self, FONT_STATUS};
use super::super::super::{fixed, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Fixed width for the `-` and `+` stepper buttons (`28 + 4 + 64 + 4 + 28 = 128 px`).
pub(crate) const STEPPER_BTN_WIDTH_PX: f32 = 28.0;
/// Fixed width for the centered numeric readout input (fits `24 px` with balanced padding).
pub(crate) const STEPPER_INPUT_WIDTH_PX: f32 = 64.0;
/// Horizontal gap between the stepper buttons and the numeric readout box.
pub(crate) const STEPPER_GAP_PX: f32 = 4.0;

/// Style handles for a compact right-aligned `- [ value ] +` stepper control.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StepperStyles {
    pub(crate) row: StyleId,
    pub(crate) btn: StyleId,
    pub(crate) input: StyleId,
    pub(crate) input_active: StyleId,
}

/// Registers compact stepper styles scaled to `metrics` (`12..=16 px`).
pub(super) fn register_for_metrics(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<StepperStyles, RegisterError> {
    let height = metrics.settings_search_height_px;
    let font_px = if metrics.ui_font_px == 13 {
        FONT_STATUS
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
    let stepper_row = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    Sizing::FitContent,
                    no_padding(),
                    AlignItems::Center,
                )
                .with_gap(Px(STEPPER_GAP_PX))
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(font_px),
            ),
    )?;
    let btn = register_btn(setup, colors, height, font_px)?;
    let input = register_input(setup, colors, height, font_px, false)?;
    let input_active = register_input(setup, colors, height, font_px, true)?;
    Ok(StepperStyles {
        row: stepper_row,
        btn,
        input,
        input_active,
    })
}

fn register_btn(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    height: f32,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(STEPPER_BTN_WIDTH_PX),
                    fixed(height),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center)
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.input_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(tokens::radii().md()))
                    .with_font_size(font_px),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_row))
                            .with_border_color(ColorVal::literal(colors.border_hover)),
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

fn register_input(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    height: f32,
    font_px: Px,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let border = if active {
        colors.accent
    } else {
        colors.input_border
    };
    let mut entry = StyleEntry::new()
        .with_layout(
            row(
                fixed(STEPPER_INPUT_WIDTH_PX),
                fixed(height),
                Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(6.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::Center)
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
        )
        .with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(colors.input_bg))
                .with_foreground(ColorVal::literal(colors.text_body))
                .with_border_color(ColorVal::literal(border))
                .with_border_widths(Edges::all(Px(1.0)))
                .with_corner_radii(Corners::all(tokens::radii().md()))
                .with_font_size(font_px),
        )
        .with_cursor(CursorIcon::Text)
        .with_transition(TransitionSpec::fast());
    if !active {
        entry = entry.with_variants(VariantSet::new().with_rule(
            StateMask::HOVER,
            PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover)),
        ));
    }
    intern(setup, entry)
}
