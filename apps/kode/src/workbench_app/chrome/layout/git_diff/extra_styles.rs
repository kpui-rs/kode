// @author kongweiguang

//! IDEA outlined ref-pill and diffstat-block styles for the Git Log panel.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::AlignItems;
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::FONT_STATUS;
use super::super::super::{intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Tinted 1px pill border for `HEAD` and local branches.
pub(super) const IDEA_PILL_HEAD_LOCAL: Color =
    Color::from_rgba8_unpremultiplied(0x5B, 0x8F, 0xF9, 0xFF);
/// Tinted 1px pill border for remote branches.
pub(super) const IDEA_PILL_REMOTE: Color =
    Color::from_rgba8_unpremultiplied(0x9B, 0x7B, 0xF7, 0xFF);
/// Tinted 1px pill border for tags.
pub(super) const IDEA_PILL_TAG: Color = Color::from_rgba8_unpremultiplied(0xE0, 0xA4, 0x58, 0xFF);

/// Returns the IDEA neutral pill fill matching the active dark or light theme.
pub(super) fn pill_fill(colors: ThemeColors) -> Color {
    if colors.dock.to_rgba8_premul()[0] < 128 {
        Color::from_rgba8_unpremultiplied(0x2B, 0x2D, 0x30, 0xFF)
    } else {
        Color::from_rgba8_unpremultiplied(0xF0, 0xF2, 0xF5, 0xFF)
    }
}

/// Registers a compact IDEA outlined ref pill: neutral fill plus crisp 1px tinted border.
pub(super) fn ref_pill_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fill: Color,
    border_color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                Sizing::FitContent,
                fixed(18.0),
                Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(4.0)),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(fill))
                    .with_foreground(ColorVal::literal(border_color))
                    .with_border_color(ColorVal::literal(border_color))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(4.0)))
                    .with_font_size(FONT_STATUS),
            )
            .with_variants(
                VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(kpui::kit::with_alpha(
                            border_color,
                            0.16,
                        )))
                        .with_border_color(ColorVal::literal(border_color)),
                ),
            ),
    )
}

/// Registers one 5x8 proportional diffstat block.
pub(super) fn stat_block(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                fixed(5.0),
                fixed(8.0),
                no_padding(),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(color))
                    .with_corner_radii(Corners::all(Px(1.0))),
            ),
    )
}

/// Registers one 8x8 lane dot using the active theme radii.
pub(super) fn lane_dot_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                fixed(8.0),
                fixed(8.0),
                no_padding(),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(color))
                    .with_corner_radii(Corners::all(super::super::super::tokens::radii().sm())),
            ),
    )
}

const fn fixed(px: f32) -> Sizing {
    Sizing::Fixed(Px(px))
}

/// Registers the subtle transparent inline parent link used in compact commit details.
pub(super) fn register_parent_link_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                Sizing::FitContent,
                fixed(18.0),
                Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(4.0)),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.accent))
                    .with_font_size(FONT_STATUS),
            )
            .with_variants(
                VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(colors.hover_row))
                        .with_foreground(ColorVal::literal(colors.text_body)),
                ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}

/// Registers a zero-size clipped style keeping accessible ref count text out of layout.
pub(super) fn register_visually_hidden_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let hidden_layout =
        super::super::super::column(fixed(0.0), fixed(0.0), no_padding(), AlignItems::Stretch)
            .with_overflow(kpui::style::OverflowAxes::all(kpui::style::Overflow::Clip));
    intern(
        setup,
        StyleEntry::new().with_layout(hidden_layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(Color::TRANSPARENT))
                .with_foreground(ColorVal::literal(colors.text_dim))
                .with_font_size(FONT_STATUS),
        ),
    )
}

/// Registers flat IDEA bottom header tabs: transparent body with a 3px `#3574F0` underline.
pub(super) fn register_header_tab_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let underline = if active { 3.0 } else { 0.0 };
    let border = if active {
        Color::from_rgba8_unpremultiplied(0x35, 0x74, 0xF0, 0xFF)
    } else {
        Color::TRANSPARENT
    };
    let foreground = if active {
        colors.text_body
    } else {
        colors.text_muted
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                Sizing::FitContent,
                fixed(super::super::super::tokens::DOCK_TAB_HEIGHT),
                Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(foreground))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(underline), Px(0.0)))
                    .with_font_size(FONT_STATUS),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new().with_foreground(ColorVal::literal(colors.text_body)),
            ))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}
