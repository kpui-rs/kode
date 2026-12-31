// @author kongweiguang
#![deny(unsafe_code)]

//! Composable style-spec helpers shared across `chrome::layout` registration modules.
//!
//! Centralizing paint/variant assembly keeps every registration table concise, preserves exact
//! pixel geometry and colors across all 12 built-in themes, and avoids repeating 20-line
//! `StyleEntry` builder chains for every button, pill, card, text role, and divider.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintOverride, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{
    AlignItems, Elevation, FontFamily, FontStyle, JustifyContent, Overflow, OverflowAxes,
    TextAlign, TextOverflow, WhiteSpace,
};
use kpui::types::{Color, Corners, FontWeight, StateMask};

use super::super::tokens;
use super::super::{fixed, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

/// Canonical clip axes applied to panels, rows, inputs, and buttons.
#[inline]
pub(super) const fn clip_all() -> OverflowAxes {
    OverflowAxes::all(Overflow::Clip)
}

/// Returns `Edges<Px>` with explicit `(top, right, bottom, left)` logical-pixel widths.
#[inline]
pub(super) const fn edges(top: f32, right: f32, bottom: f32, left: f32) -> Edges<Px> {
    Edges::new(Px(top), Px(right), Px(bottom), Px(left))
}

/// Returns horizontal-only padding (`top = 0, bottom = 0`).
#[inline]
pub(super) const fn pad_lr(left: f32, right: f32) -> Edges<Px> {
    edges(0.0, right, 0.0, left)
}

/// Returns symmetric vertical/horizontal padding.
#[inline]
pub(super) const fn pad_vh(vertical: f32, horizontal: f32) -> Edges<Px> {
    edges(vertical, horizontal, vertical, horizontal)
}

/// Returns a single-edge hairline border mask.
#[inline]
pub(super) const fn bottom_line(px: f32) -> Edges<Px> {
    edges(0.0, 0.0, px, 0.0)
}

/// Returns a left-edge-only hairline border mask.
#[inline]
pub(super) const fn left_line(px: f32) -> Edges<Px> {
    edges(0.0, 0.0, 0.0, px)
}

/// Returns a right-edge-only hairline border mask.
#[inline]
pub(super) const fn right_line(px: f32) -> Edges<Px> {
    edges(0.0, px, 0.0, 0.0)
}

/// Returns a top-edge-only hairline border mask.
#[inline]
pub(super) const fn top_line(px: f32) -> Edges<Px> {
    edges(px, 0.0, 0.0, 0.0)
}

/// Returns the canonical UI font size matching `metrics`, preserving `12px` at the `13px` base.
#[inline]
pub(super) fn ui_font(metrics: tokens::UiScaleMetrics) -> Px {
    if metrics.ui_font_px == 13 {
        tokens::font_scale().sm()
    } else {
        Px(f32::from(metrics.ui_font_px))
    }
}

/// Returns whether a background color falls on the dark side of the luminance midpoint.
#[inline]
pub(super) fn is_dark(bg: Color) -> bool {
    let [r, g, b, _] = bg.to_rgba8_premul();
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b) < 128.0
}

/// Builds a `PaintStyle` with background, foreground, and font size.
#[inline]
pub(super) fn paint_box(bg: Color, fg: Color, font_size: Px) -> PaintStyle {
    PaintStyle::new()
        .with_background(ColorVal::literal(bg))
        .with_foreground(ColorVal::literal(fg))
        .with_font_size(font_size)
}

/// Builds a `PaintStyle` with background, foreground, border, corner radius, and font size.
#[inline]
pub(super) fn paint_card(
    bg: Color,
    fg: Color,
    border_color: Color,
    border_widths: Edges<Px>,
    radius: Px,
    font_size: Px,
) -> PaintStyle {
    paint_box(bg, fg, font_size)
        .with_border_color(ColorVal::literal(border_color))
        .with_border_widths(border_widths)
        .with_corner_radii(Corners::all(radius))
}

/// Builds a `PaintOverride` changing only background color.
#[inline]
pub(super) fn ov_bg(bg: Color) -> PaintOverride {
    PaintOverride::new().with_background(ColorVal::literal(bg))
}

/// Builds a `PaintOverride` changing only foreground color.
#[inline]
pub(super) fn ov_fg(fg: Color) -> PaintOverride {
    PaintOverride::new().with_foreground(ColorVal::literal(fg))
}

/// Builds a `PaintOverride` changing background and foreground colors.
#[inline]
pub(super) fn ov_bg_fg(bg: Color, fg: Color) -> PaintOverride {
    PaintOverride::new()
        .with_background(ColorVal::literal(bg))
        .with_foreground(ColorVal::literal(fg))
}

/// Builds a `PaintOverride` changing background and border colors.
#[inline]
pub(super) fn ov_bg_border(bg: Color, border: Color) -> PaintOverride {
    PaintOverride::new()
        .with_background(ColorVal::literal(bg))
        .with_border_color(ColorVal::literal(border))
}

/// Builds a `VariantSet` with hover and optional active overrides.
#[inline]
pub(super) fn hover_active(hover: PaintOverride, active: Option<PaintOverride>) -> VariantSet {
    let vs = VariantSet::new().with_rule(StateMask::HOVER, hover);
    match active {
        Some(rule) => vs.with_rule(StateMask::ACTIVE, rule),
        None => vs,
    }
}

/// Interns a flat or bordered surface with explicit border edges and corner radius.
#[allow(
    clippy::too_many_arguments,
    reason = "Single shared bordered-box registration entry point"
)]
pub(super) fn bordered(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    bg: Color,
    fg: Color,
    border_color: Color,
    border_widths: Edges<Px>,
    radius: Px,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(paint_card(bg, fg, border_color, border_widths, radius, font_size)),
    )
}

/// Interns a rounded bordered card carrying a live GPU `Elevation` drop shadow.
#[allow(
    clippy::too_many_arguments,
    reason = "Single shared elevated-card registration entry point"
)]
pub(super) fn elevated(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    bg: Color,
    fg: Color,
    border_color: Color,
    radius: Px,
    font_size: Px,
    elevation: Elevation,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            paint_card(bg, fg, border_color, Edges::all(Px(1.0)), radius, font_size)
                .with_elevation(elevation),
        ),
    )
}

/// Interns an interactive style entry with variants, cursor, and optional transition.
pub(super) fn interactive(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    paint: PaintStyle,
    variants: VariantSet,
    cursor: CursorIcon,
    transition: Option<TransitionSpec>,
) -> Result<StyleId, RegisterError> {
    let mut entry = StyleEntry::new()
        .with_layout(layout)
        .with_paint(paint)
        .with_variants(variants)
        .with_cursor(cursor);
    if let Some(spec) = transition {
        entry = entry.with_transition(spec);
    }
    intern(setup, entry)
}

/// Interns a background-only fill style (e.g., intraline diff tint or strike highlight).
pub(super) fn bg_only(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    bg: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(PaintStyle::new().with_background(ColorVal::literal(bg))),
    )
}

/// Interns a foreground-only or wrapped UI text style with explicit weight and wrapping.
pub(super) fn text_role(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: Color,
    font_size: Px,
    weight: FontWeight,
    wrap: WhiteSpace,
    ellipsis: bool,
) -> Result<StyleId, RegisterError> {
    let paint = PaintStyle::new()
        .with_foreground(ColorVal::literal(fg))
        .with_font_size(font_size)
        .with_font_weight(weight)
        .with_white_space(wrap);
    let mut entry = StyleEntry::new().with_paint(paint);
    if ellipsis {
        entry = entry.with_layout(
            LayoutStyle::new()
                .with_width(grow_min_zero())
                .with_height(Sizing::FitContent)
                .with_overflow(clip_all())
                .with_text_overflow(TextOverflow::Ellipsis),
        );
    } else if matches!(wrap, WhiteSpace::Normal) {
        entry = entry.with_layout(
            LayoutStyle::new()
                .with_width(grow_min_zero())
                .with_height(Sizing::FitContent),
        );
    }
    intern(setup, entry)
}

/// Interns a styled inline span with explicit family, weight, style, and size.
pub(super) fn inline_span(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: Color,
    family: FontFamily,
    weight: FontWeight,
    style: FontStyle,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(fg))
                .with_font_family(family)
                .with_font_weight(weight)
                .with_font_style(style)
                .with_font_size(font_size),
        ),
    )
}

/// Interns a centered icon button with explicit hover, optional active, and transition spec.
#[allow(
    clippy::too_many_arguments,
    reason = "Shared icon-button builder replacing duplicated 30-line registrations"
)]
pub(super) fn icon_btn(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    width: f32,
    height: f32,
    radius: Px,
    font_size: Px,
    base_bg: Color,
    base_fg: Color,
    hover: PaintOverride,
    active: Option<PaintOverride>,
    transition: TransitionSpec,
) -> Result<StyleId, RegisterError> {
    let layout = row(fixed(width), fixed(height), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center)
        .with_overflow(clip_all());
    let paint = paint_box(base_bg, base_fg, font_size).with_corner_radii(Corners::all(radius));
    interactive(
        setup,
        layout,
        paint,
        hover_active(hover, active),
        CursorIcon::Pointer,
        Some(transition),
    )
}

/// Interns a horizontal table cell with right-edge divider and text alignment.
pub(super) fn table_cell(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    fg: Color,
    border: Color,
    border_widths: Edges<Px>,
    align: TextAlign,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            paint_box(Color::TRANSPARENT, fg, font_size)
                .with_border_color(ColorVal::literal(border))
                .with_border_widths(border_widths)
                .with_text_align(align)
                .with_white_space(WhiteSpace::Normal),
        ),
    )
}

/// Interns a fixed-height horizontal row padded left/right with gap and optional clip.
#[inline]
pub(super) fn pad_row(width: Sizing, height: f32, left: f32, right: f32, gap: f32) -> LayoutStyle {
    row(width, fixed(height), pad_lr(left, right), AlignItems::Center).with_gap(Px(gap))
}
