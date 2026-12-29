// @author kongweiguang
#![deny(unsafe_code)]

//! Docked and floating Markdown Table of Contents (TOC) rail styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry, StyleId,
    ValueState,
};
use kpui::style::{
    AlignItems, Elevation, Overflow, OverflowAxes, TextOverflow, WhiteSpace,
};
use kpui::types::{Color, Corners, FontWeight};

use super::super::super::{column, fixed, grow_min_zero, intern, row, tokens};
use super::bordered_box;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Registers opaque floating popup and docked rail styles for the Markdown TOC.
///
/// Forces alpha `255` and `Elevation::Medium` on the floating popup so GFM tables underneath
/// never bleed through, and keeps TOC labels single-line with ellipsis so dynamic height never
/// slices wrapped bottom entries.
pub(super) fn register_toc_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let docked_layout =
        column(fixed(200.0), grow_min_zero(), Edges::all(sp.s8()), AlignItems::Stretch)
            .with_gap(Px(2.0))
            .with_overflow(clip);
    let left_line = Edges::new(Px(0.0), Px(0.0), Px(0.0), tokens::DIVIDER_PX);
    let toc_rail = bordered_box(setup, docked_layout, colors.dock, colors.text_muted, colors.divider, left_line, Corners::all(Px(0.0)), fs.sm())?;
    let toc_floating = register_toc_floating(setup, colors, clip)?;
    let item_layout = row(grow_min_zero(), fixed(24.0), Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()), AlignItems::Center)
        .with_overflow(clip)
        .with_text_overflow(TextOverflow::Ellipsis);
    let active_border = Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(2.0));
    let toc_item = bordered_box(setup, item_layout, Color::TRANSPARENT, colors.text_muted, Color::TRANSPARENT, active_border, Corners::all(rad.sm()), fs.sm())?;
    let toc_item_active = bordered_box(setup, item_layout, colors.active_line, colors.accent, colors.accent, active_border, Corners::all(rad.sm()), fs.sm())?;
    let toc_text_layout = LayoutStyle::new()
        .with_width(grow_min_zero())
        .with_height(Sizing::FitContent)
        .with_overflow(clip)
        .with_text_overflow(TextOverflow::Ellipsis);
    let toc_item_text = toc_text_style(setup, toc_text_layout, colors.text_muted, fs.sm(), FontWeight::NORMAL)?;
    let toc_item_text_active = toc_text_style(setup, toc_text_layout, colors.accent, fs.sm(), FontWeight::BOLD)?;
    Ok((toc_rail, toc_floating, toc_item, toc_item_active, toc_item_text, toc_item_text_active))
}

fn register_toc_floating(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    clip: OverflowAxes,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let float_layout = column(
        grow_min_zero(),
        Sizing::FitContent,
        Edges::new(Px(8.0), sp.s8(), Px(8.0), sp.s8()),
        AlignItems::Stretch,
    )
    .with_gap(Px(2.0))
    .with_overflow(clip);
    let opaque_popup = opaque_rgb(colors.popup);
    intern(
        setup,
        StyleEntry::new().with_layout(float_layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(opaque_popup))
                .with_foreground(ColorVal::literal(colors.text_muted))
                .with_border_color(ColorVal::literal(colors.popup_border))
                .with_border_widths(Edges::all(tokens::DIVIDER_PX))
                .with_corner_radii(Corners::all(rad.md()))
                .with_elevation(Elevation::Medium)
                .with_font_size(fs.sm()),
        ),
    )
}

/// Returns an opaque copy of `color` by inverting premultiplication when `alpha` is in `1..255`.
///
/// Prevents darkening RGB channels when a theme supplies a translucent popup surface.
fn opaque_rgb(color: Color) -> Color {
    let [pr, pg, pb, a] = color.to_rgba8_premul();
    if a == 255 {
        return color;
    }
    if a == 0 {
        return Color::from_rgba8_unpremultiplied(0, 0, 0, 255);
    }
    let unpremul = |c: u8| -> u8 {
        (((u32::from(c) * 255) + (u32::from(a) / 2)) / u32::from(a)).min(255) as u8
    };
    Color::from_rgba8_unpremultiplied(unpremul(pr), unpremul(pg), unpremul(pb), 255)
}

fn toc_text_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    foreground: Color,
    font_size: Px,
    weight: FontWeight,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(foreground))
                .with_font_size(font_size)
                .with_font_weight(weight)
                .with_white_space(WhiteSpace::NoWrap),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_rgb_preserves_straight_channels_for_translucent_and_opaque_popups() {
        let opaque = Color::from_rgba8_unpremultiplied(30, 34, 42, 255);
        assert_eq!(opaque_rgb(opaque), opaque);

        let translucent = Color::from_rgba8_unpremultiplied(200, 100, 50, 128);
        let [r, g, b, a] = opaque_rgb(translucent).to_rgba8_premul();
        assert_eq!(a, 255);
        assert!(r.abs_diff(200) <= 1, "expected r≈200, got {r}");
        assert!(g.abs_diff(100) <= 1, "expected g≈100, got {g}");
        assert!(b.abs_diff(50) <= 1, "expected b≈50, got {b}");

        assert_eq!(opaque_rgb(Color::TRANSPARENT), Color::BLACK);
    }
}
