// @author kongweiguang
#![deny(unsafe_code)]

//! Extra dock/editor surface styles (centered preview canvas and recovery banner bar).

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, Edges, PaintStyle, Px, StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::Color;

use crate::workbench_app::chrome::tokens;
use crate::workbench_app::chrome::{
    column, container, fixed, grow, grow_min_zero, intern, no_padding, row,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Registers `(centered_body, banner_bar)` for image preview centering and recovery banners.
pub(super) fn register_extra_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let centered_body = container(
        setup,
        column(grow(), grow_min_zero(), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center)
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
        Color::TRANSPARENT,
        colors.text_body,
        tokens::font_scale().base(),
    )?;
    // Standard pill buttons are 27px tall; a 34px bar centers them with even vertical breathing room.
    let banner_bar = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(34.0),
                    Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(6.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.card_elevated))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))
                    .with_font_size(tokens::font_scale().sm()),
            ),
    )?;
    Ok((centered_body, banner_bar))
}
