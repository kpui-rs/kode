// @author kongweiguang
#![deny(unsafe_code)]

//! Fit-content segmented, action, link, and footer button styles for Settings.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, CursorIcon, Edges, Px, Sizing, StyleId, TransitionSpec, ValueState};
use kpui::style::{AlignItems, ConstraintBounds, JustifyContent};
use kpui::types::Color;

use super::super::super::tokens;
use super::super::super::{container, grow_min_zero, no_padding, row};
use super::super::spec::{
    bordered, clip_all, hover_active, interactive, ov_bg_fg, pad_lr, pad_vh, paint_card, ui_font,
};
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

#[derive(Clone, Copy)]
struct PillSpec {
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
    cursor: CursorIcon,
}

impl PillSpec {
    const fn base(height: f32, pad_x: f32, colors: ThemeColors) -> Self {
        Self {
            height, pad_x, min_width: None,
            bg: colors.input_bg, fg: colors.text_body, border: colors.input_border,
            hover_bg: colors.active_row, hover_fg: colors.text_body, hover_border: colors.border_hover,
            active_bg: colors.active_surface, cursor: CursorIcon::Pointer,
        }
    }
    const fn accent(mut self, c: ThemeColors) -> Self {
        self.bg = c.accent_fill; self.fg = Color::WHITE; self.border = c.accent_fill;
        self.hover_bg = c.accent_hover; self.hover_fg = Color::WHITE; self.hover_border = c.accent_hover;
        self.active_bg = c.accent_active; self
    }
    const fn transparent(mut self, c: ThemeColors, fg: Color) -> Self {
        self.bg = Color::TRANSPARENT; self.fg = fg; self.border = Color::TRANSPARENT;
        self.hover_fg = c.text_body; self.hover_border = Color::TRANSPARENT; self
    }
    const fn disabled(mut self, c: ThemeColors) -> Self {
        self.fg = c.text_dim; self.border = c.divider;
        self.hover_bg = self.bg; self.hover_fg = c.text_dim; self.hover_border = c.divider;
        self.active_bg = self.bg; self.cursor = CursorIcon::NotAllowed; self
    }
    fn footer(mut self, c: ThemeColors, ui_font_size: u8) -> Self {
        self.pad_x = 14.0;
        self.min_width = Some(Px(tokens::scaled_button_width(72.0, ui_font_size)));
        self.bg = c.dock; self
    }
}

/// Registers Settings buttons scaled to `metrics` (`12..=16 px`) so larger fonts never clip.
pub(super) fn register_for_metrics(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<ButtonStyles, RegisterError> {
    let seg_h = metrics.settings_segment_height_px;
    let btn_h = metrics.settings_button_height_px;
    let font_px = ui_font(metrics);
    let p = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, s: PillSpec| {
        let mut l = row(Sizing::FitContent, Sizing::Fixed(Px(s.height)), pad_lr(s.pad_x, s.pad_x), AlignItems::Center)
            .with_justify_content(JustifyContent::Center).with_overflow(clip_all());
        if let Some(mw) = s.min_width { l = l.with_bounds(ConstraintBounds::new().with_min_width(mw)); }
        interactive(
            setup, l,
            paint_card(s.bg, s.fg, s.border, Edges::all(Px(1.0)), Px(6.0), font_px),
            hover_active(ov_bg_fg(s.hover_bg, s.hover_fg).with_border_color(kpui::prelude::ColorVal::literal(s.hover_border)), Some(ov_bg_fg(s.active_bg, s.hover_fg))),
            s.cursor, Some(TransitionSpec::fast()),
        )
    };
    let badge = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, overridden: bool| {
        let (bg, fg, b) = if overridden { (colors.accent_soft, colors.accent, colors.accent) } else { (colors.dock, colors.text_dim, colors.divider) };
        bordered(
            setup,
            row(Sizing::FitContent, Sizing::FitContent, pad_vh(1.0, 6.0), AlignItems::Center).with_justify_content(JustifyContent::Center).with_overflow(clip_all()),
            bg, fg, b, Edges::all(Px(1.0)), Px(4.0), Px((font_px.0 - 1.5).max(10.0)),
        )
    };
    let fsec = PillSpec::base(btn_h, 14.0, colors).footer(colors, metrics.ui_font_px);
    Ok(ButtonStyles {
        segment: p(setup, PillSpec::base(seg_h, 12.0, colors).transparent(colors, colors.text_body))?,
        segment_active: p(setup, PillSpec::base(seg_h, 12.0, colors).accent(colors))?,
        action: p(setup, PillSpec::base(btn_h, 12.0, colors))?,
        action_primary: p(setup, PillSpec::base(btn_h, 12.0, colors).accent(colors))?,
        action_disabled: p(setup, PillSpec::base(btn_h, 12.0, colors).disabled(colors))?,
        footer_link: p(setup, PillSpec::base(btn_h, 12.0, colors).transparent(colors, colors.text_muted))?,
        footer_primary: p(setup, fsec.accent(colors))?,
        footer_secondary: p(setup, fsec)?,
        footer_secondary_disabled: p(setup, fsec.disabled(colors))?,
        keymap_row: container(
            setup,
            row(grow_min_zero(), Sizing::Fixed(Px((btn_h + 8.0).max(34.0))), pad_vh(2.0, 0.0), AlignItems::Center)
                .with_justify_content(JustifyContent::SpaceBetween).with_gap(tokens::spacing().s8()).with_overflow(clip_all()),
            Color::TRANSPARENT, colors.text_muted, font_px,
        )?,
        provenance_badge: badge(setup, false)?,
        provenance_badge_override: badge(setup, true)?,
        title_badge_group: container(
            setup,
            row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(tokens::spacing().s8()),
            Color::TRANSPARENT, colors.text_body, font_px,
        )?,
    })
}
