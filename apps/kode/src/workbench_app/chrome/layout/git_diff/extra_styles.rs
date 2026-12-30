// @author kongweiguang

//! Winc soft-tinted ref-pill, 6x6 diffstat-block, and Git Log header tab styles.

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

/// Registers a subtle dark/light bordered ref pill (`r=4`, `h=18`, `1px` border, leading icon gap `3px`).
pub(super) fn ref_pill_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fill: Color,
    border: Color,
    ink: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(18.0),
                    Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(5.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(3.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(fill))
                    .with_foreground(ColorVal::literal(ink))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(4.0)))
                    .with_font_size(Px(11.0)),
            )
            .with_variants(
                VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new().with_background(ColorVal::literal(
                        kpui::kit::with_alpha(ink, 0.14),
                    )),
                ),
            ),
    )
}

/// Registers one compact lane dot matching Winc's `6.5px` commit circle diameter.
pub(super) fn lane_dot_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(row(
                fixed(7.0),
                fixed(7.0),
                no_padding(),
                AlignItems::Center,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(color))
                    .with_corner_radii(Corners::all(Px(3.5))),
            ),
    )
}

const fn fixed(px: f32) -> Sizing {
    Sizing::Fixed(Px(px))
}

/// Registers the subtle transparent inline parent/child hash link inside commit details.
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
                    .with_corner_radii(Corners::all(Px(4.0)))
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

/// Registers flat bottom header tabs: transparent body with a 3px theme-accent underline.
pub(super) fn register_header_tab_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let underline = if active { 3.0 } else { 0.0 };
    // Bind the active underline to theme.accent so every preset stays cohesive with editor tabs.
    let border = if active {
        colors.accent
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
