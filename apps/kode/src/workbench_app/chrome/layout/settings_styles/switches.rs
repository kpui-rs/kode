// @author kongweiguang

//! Pill toggle switch tracks and circular knob styles for Settings.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, StyleEntry, StyleId, TransitionSpec, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, PaintOverride, PaintStyle, VariantSet};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::{self, FONT_MICRO, TIGHT_GAP, PANEL_INSET};
use super::super::super::{card, fixed, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Registers pill toggle tracks and circular knob style with smooth color crossfades.
pub(super) fn register_switches(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let on_hover = kpui::kit::mix(Color::WHITE, colors.switch_on, 0.08);
    let off = switch_track(
        setup,
        JustifyContent::Start,
        colors.switch_off,
        colors.input_border,
        colors.switch_off,
        colors.border_hover,
    )?;
    let on = switch_track(
        setup,
        JustifyContent::End,
        colors.switch_on,
        colors.switch_on,
        on_hover,
        on_hover,
    )?;
    let knob = card(
        setup,
        row(fixed(16.0), fixed(16.0), no_padding(), AlignItems::Center),
        Color::WHITE,
        Color::WHITE,
        FONT_MICRO,
        Color::WHITE,
        tokens::radii().lg(),
    )?;
    Ok((off, on, knob))
}

/// Builds one pill switch track with hover feedback and a 150ms color transition.
fn switch_track(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    justify: JustifyContent,
    bg: Color,
    border: Color,
    hover_bg: Color,
    hover_border: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(36.0),
                    fixed(20.0),
                    Edges::all(TIGHT_GAP),
                    AlignItems::Center,
                )
                .with_justify_content(justify),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(Color::WHITE))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(PANEL_INSET))
                    .with_font_size(FONT_MICRO),
            )
            .with_variants(
                VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(hover_bg))
                        .with_border_color(ColorVal::literal(hover_border)),
                ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::normal()),
    )
}
