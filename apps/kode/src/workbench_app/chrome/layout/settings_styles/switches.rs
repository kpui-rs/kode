// @author kongweiguang

//! Pill toggle switch tracks and circular knob styles for Settings.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, StyleEntry, StyleId, TransitionSpec, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, PaintOverride, PaintStyle, VariantSet};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::{card, fixed, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgb};

/// Registers pill toggle tracks and circular knob style with smooth color crossfades.
pub(super) fn register_switches(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let [r, g, b, _] = colors.switch_on.to_rgba8_premul();
    let on_hover = rgb(
        r.saturating_add(18),
        g.saturating_add(18),
        b.saturating_add(18),
    );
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
        Px(10.0),
        Color::WHITE,
        Px(8.0),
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
                    Edges::all(Px(2.0)),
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
                    .with_corner_radii(Corners::all(Px(10.0)))
                    .with_font_size(Px(10.0)),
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
