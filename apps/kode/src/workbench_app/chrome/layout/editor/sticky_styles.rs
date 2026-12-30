// @author kongweiguang
#![deny(unsafe_code)]

//! Pre-registered interactive Sticky Scroll header styles with pointer cursor and hover tint.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintStyle, Px, Sizing, StateMask, StyleEntry,
    StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, OverflowAxes, PaintOverride, TransitionSpec, VariantSet};
use kpui::types::Color;

use crate::workbench_app::chrome::{column, fixed, grow_min_zero, intern, no_padding, row, tokens};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Bundled Sticky Scroll style IDs for one integer editor font-size tier.
#[derive(Clone, Copy, Debug)]
pub(in crate::workbench_app::chrome) struct StickyTierStyles {
    pub(in crate::workbench_app::chrome) root: StyleId,
    pub(in crate::workbench_app::chrome) row: StyleId,
    pub(in crate::workbench_app::chrome) gutter: StyleId,
    pub(in crate::workbench_app::chrome) code_layer: StyleId,
}

/// Registers elevated sticky root, hover-highlighted pointer row, gutter, and code layer styles.
///
/// Computing a distinct `sticky_hover_bg` keeps hover feedback visible in both Dark and Light
/// themes even when a preset maps `hover_row` to the same RGB value as `sticky_bg`.
pub(in crate::workbench_app::chrome) fn register_sticky_tier(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    row_h: f32,
    font_px: Px,
) -> Result<StickyTierStyles, RegisterError> {
    let sp = tokens::spacing();
    let clip = OverflowAxes::all(kpui::style::Overflow::Hidden);
    let sticky_bg = if colors.card_elevated == colors.card {
        kpui::kit::mix(colors.card, colors.divider, 0.45)
    } else {
        colors.card_elevated
    };
    let sticky_hover_bg = if colors.hover_row == sticky_bg {
        kpui::kit::mix(sticky_bg, colors.text_body, 0.08)
    } else {
        colors.hover_row
    };
    let root = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    grow_min_zero(),
                    Sizing::FitContent,
                    Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)),
                    AlignItems::Stretch,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(sticky_bg))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0))),
            ),
    )?;
    let row_id = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(clip))
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)).with_foreground(ColorVal::literal(colors.text_body)).with_font_size(font_px))
            .with_variants(VariantSet::new().with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::literal(sticky_hover_bg))))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    let gutter = pointer_surface(
        setup,
        row(fixed(54.0), fixed(row_h), Edges::new(Px(0.0), sp.s4(), Px(0.0), Px(0.0)), AlignItems::Center)
            .with_gap(sp.s6())
            .with_justify_content(JustifyContent::End),
        colors.gutter_dim,
        font_px,
    )?;
    let code_layer = pointer_surface(
        setup,
        row(grow_min_zero(), fixed(row_h), Edges::new(Px(0.0), Px(0.0), Px(0.0), sp.s6()), AlignItems::Center)
            .with_overflow(clip),
        colors.text_body,
        font_px,
    )?;
    Ok(StickyTierStyles { root, row: row_id, gutter, code_layer })
}

fn pointer_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: kpui::prelude::LayoutStyle,
    fg: Color,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(fg))
                    .with_font_size(font_px),
            )
            .with_cursor(CursorIcon::Pointer),
    )
}
