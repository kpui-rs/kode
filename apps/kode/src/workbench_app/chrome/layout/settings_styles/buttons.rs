// @author kongweiguang
#![deny(unsafe_code)]

//! Fit-content segmented, action, link, and footer button styles for Settings.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec,
    ValueState,
};
use kpui::style::{
    AlignItems, ConstraintBounds, JustifyContent, Overflow, OverflowAxes, PaintOverride,
    PaintStyle, VariantSet,
};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::FONT_STATUS;
use super::super::super::{intern, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// All `FitContent` Settings button variants used by pages, footers, and actions.
#[derive(Clone, Copy, Debug)]
pub(super) struct ButtonStyles {
    pub(super) segment: StyleId,
    pub(super) segment_active: StyleId,
    pub(super) action: StyleId,
    pub(super) action_primary: StyleId,
    pub(super) action_disabled: StyleId,
    pub(super) footer_link: StyleId,
    pub(super) footer_primary: StyleId,
    pub(super) footer_secondary: StyleId,
    pub(super) footer_secondary_disabled: StyleId,
    pub(super) keymap_row: StyleId,
    pub(super) provenance_badge: StyleId,
    pub(super) provenance_badge_override: StyleId,
    pub(super) title_badge_group: StyleId,
}

/// Complete visual description of one intrinsic-width Settings pill button.
#[derive(Clone, Copy)]
struct PillSpec {
    width: Sizing,
    height: f32,
    pad_x: f32,
    min_width: Option<Px>,
    bg: Color,
    fg: Color,
    border: Color,
    hover_bg: Color,
    hover_fg: Color,
    hover_border: Color,
    active_bg: Color,
    radius: Px,
    cursor: CursorIcon,
}

impl PillSpec {
    /// Base intrinsic-width segmented or action pill.
    const fn base(height: f32, pad_x: f32, colors: ThemeColors) -> Self {
        Self {
            width: Sizing::FitContent,
            height,
            pad_x,
            min_width: None,
            bg: colors.input_bg,
            fg: colors.text_body,
            border: colors.input_border,
            hover_bg: colors.active_row,
            hover_fg: colors.text_body,
            hover_border: colors.border_hover,
            active_bg: colors.active_surface,
            radius: Px(6.0),
            cursor: CursorIcon::Pointer,
        }
    }

    /// Applies the accent fill of an active segment or primary action.
    const fn with_accent(mut self, colors: ThemeColors) -> Self {
        self.bg = colors.accent_fill;
        self.fg = Color::WHITE;
        self.border = colors.accent_fill;
        self.hover_bg = colors.accent_hover;
        self.hover_fg = Color::WHITE;
        self.hover_border = colors.accent_hover;
        self.active_bg = colors.accent_active;
        self
    }

    /// Applies a transparent fill and border for inline segments and footer links.
    const fn with_transparent(mut self, colors: ThemeColors, fg: Color) -> Self {
        self.bg = Color::TRANSPARENT;
        self.fg = fg;
        self.border = Color::TRANSPARENT;
        self.hover_fg = colors.text_body;
        self.hover_border = Color::TRANSPARENT;
        self
    }

    /// Applies muted disabled appearance and a not-allowed cursor.
    const fn with_disabled(mut self, colors: ThemeColors) -> Self {
        self.fg = colors.text_dim;
        self.border = colors.divider;
        self.hover_bg = self.bg;
        self.hover_fg = colors.text_dim;
        self.hover_border = colors.divider;
        self.active_bg = self.bg;
        self.cursor = CursorIcon::NotAllowed;
        self
    }

    /// Applies IDEA footer minimum width scaled for the active UI font size.
    fn with_footer(mut self, colors: ThemeColors, ui_font_size: u8) -> Self {
        self.pad_x = 14.0;
        self.min_width = Some(Px(super::super::super::tokens::scaled_button_width(
            72.0,
            ui_font_size,
        )));
        self.bg = colors.dock;
        self
    }
}

/// Registers Settings buttons scaled to `metrics` (`12..=16 px`) so larger fonts never clip.
pub(super) fn register_for_metrics(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: super::super::super::tokens::UiScaleMetrics,
) -> Result<ButtonStyles, RegisterError> {
    let seg_h = metrics.settings_segment_height_px;
    let btn_h = metrics.settings_button_height_px;
    let font_px = if metrics.ui_font_px == 13 {
        FONT_STATUS
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
    let segment = PillSpec::base(seg_h, 12.0, colors).with_transparent(colors, colors.text_body);
    let segment_active = PillSpec::base(seg_h, 12.0, colors).with_accent(colors);
    let action = PillSpec::base(btn_h, 12.0, colors);
    let action_primary = PillSpec::base(btn_h, 12.0, colors).with_accent(colors);
    let action_disabled = PillSpec::base(btn_h, 12.0, colors).with_disabled(colors);
    let footer_link =
        PillSpec::base(btn_h, 12.0, colors).with_transparent(colors, colors.text_muted);
    let footer_primary = PillSpec::base(btn_h, 14.0, colors)
        .with_footer(colors, metrics.ui_font_px)
        .with_accent(colors);
    let footer_secondary =
        PillSpec::base(btn_h, 14.0, colors).with_footer(colors, metrics.ui_font_px);
    let footer_secondary_disabled = footer_secondary.with_disabled(colors);
    Ok(ButtonStyles {
        segment: pill(setup, segment, font_px)?,
        segment_active: pill(setup, segment_active, font_px)?,
        action: pill(setup, action, font_px)?,
        action_primary: pill(setup, action_primary, font_px)?,
        action_disabled: pill(setup, action_disabled, font_px)?,
        footer_link: pill(setup, footer_link, font_px)?,
        footer_primary: pill(setup, footer_primary, font_px)?,
        footer_secondary: pill(setup, footer_secondary, font_px)?,
        footer_secondary_disabled: pill(setup, footer_secondary_disabled, font_px)?,
        keymap_row: register_keymap_row(setup, colors, metrics)?,
        provenance_badge: register_badge(setup, colors, false, font_px)?,
        provenance_badge_override: register_badge(setup, colors, true, font_px)?,
        title_badge_group: register_title_badge_group(setup, colors, font_px)?,
    })
}

/// Registers a comfortable Keymap row tall enough for full rounded `Record` button borders.
fn register_keymap_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: super::super::super::tokens::UiScaleMetrics,
) -> Result<StyleId, RegisterError> {
    let sp = super::super::super::tokens::spacing();
    let row_h = (metrics.settings_button_height_px + 8.0).max(34.0);
    let font_px = if metrics.ui_font_px == 13 {
        super::super::super::tokens::font_scale().sm()
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::Grow {
                        weight: 1.0,
                        min: Some(Px(0.0)),
                        max: None,
                    },
                    Sizing::Fixed(Px(row_h)),
                    Edges::new(Px(2.0), Px(0.0), Px(2.0), Px(0.0)),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::SpaceBetween)
                .with_gap(sp.s8())
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_font_size(font_px),
            ),
    )
}

/// Registers a subtle provenance pill separating `Default`/`Global` badges from titles.
fn register_badge(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    overridden: bool,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    let (bg, fg, border) = if overridden {
        (colors.accent_soft, colors.accent, colors.accent)
    } else {
        (colors.dock, colors.text_dim, colors.divider)
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    Sizing::FitContent,
                    Edges::new(Px(1.0), Px(6.0), Px(1.0), Px(6.0)),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center)
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(4.0)))
                    .with_font_size(Px((font_px.0 - 1.5).max(10.0))),
            ),
    )
}

/// Registers the title+badge header row with crisp horizontal separation (`8px` gap).
fn register_title_badge_group(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    Sizing::FitContent,
                    Edges::all(Px(0.0)),
                    AlignItems::Center,
                )
                .with_gap(super::super::super::tokens::spacing().s8()),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(font_px),
            ),
    )
}

/// Builds one `FitContent` pill whose intrinsic label width can never clip a localized string.
fn pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    spec: PillSpec,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    let mut layout = row(
        spec.width,
        Sizing::Fixed(Px(spec.height)),
        Edges::new(Px(0.0), Px(spec.pad_x), Px(0.0), Px(spec.pad_x)),
        AlignItems::Center,
    )
    .with_justify_content(JustifyContent::Center)
    .with_overflow(OverflowAxes::all(Overflow::Clip));
    if let Some(min_width) = spec.min_width {
        layout = layout.with_bounds(ConstraintBounds::new().with_min_width(min_width));
    }
    let hover = PaintOverride::new()
        .with_background(ColorVal::literal(spec.hover_bg))
        .with_foreground(ColorVal::literal(spec.hover_fg))
        .with_border_color(ColorVal::literal(spec.hover_border));
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(spec.bg))
                    .with_foreground(ColorVal::literal(spec.fg))
                    .with_border_color(ColorVal::literal(spec.border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(spec.radius))
                    .with_font_size(font_px),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, hover)
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(spec.active_bg))
                            .with_foreground(ColorVal::literal(spec.hover_fg)),
                    ),
            )
            .with_cursor(spec.cursor)
            .with_transition(TransitionSpec::fast()),
    )
}
