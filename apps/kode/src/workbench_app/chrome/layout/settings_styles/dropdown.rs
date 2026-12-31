// @author kongweiguang
#![deny(unsafe_code)]

//! Desktop IDE Settings dropdown trigger, anchored popup list, and sidebar chevron-slot styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, CursorIcon, Edges, PaintStyle, Px, Sizing, StyleEntry, StyleId, TransitionSpec, ValueState};
use kpui::style::{AlignItems, Elevation, JustifyContent};
use kpui::types::Color;

use super::super::super::tokens::{self, FONT_STATUS};
use super::super::super::{column, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::super::spec::{
    clip_all, elevated, hover_active, icon_btn, interactive, ov_bg, ov_bg_border, ov_bg_fg, pad_lr,
    paint_box, paint_card,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Fixed leading chevron slot width reserved on every top-level Settings category.
pub(crate) const NAV_CHEVRON_SLOT_PX: f32 = 16.0;
/// Fixed child indent width applied uniformly to nested Settings tree pages.
pub(crate) const NAV_CHILD_INDENT_PX: f32 = 24.0;

/// Style handles for Settings dropdowns and aligned sidebar tree slots.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DropdownStyles {
    pub(crate) chevron_slot: StyleId,
    pub(crate) chevron_spacer: StyleId,
    pub(crate) child_indent: StyleId,
    pub(crate) trigger: StyleId,
    pub(crate) trigger_open: StyleId,
    pub(crate) trigger_label: StyleId,
    pub(crate) trigger_chevron: StyleId,
    pub(crate) popup_scrim: StyleId,
    pub(crate) popup_card: StyleId,
    pub(crate) option_row: StyleId,
    pub(crate) option_row_active: StyleId,
    pub(crate) option_check: StyleId,
}

/// Registers dropdown trigger/option styles scaled to one `UiScaleMetrics` tier (`12..=16 px`).
pub(super) fn register_for_metrics(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<DropdownStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let clip = clip_all();
    let fg = colors.text_body;
    let label_px = Px(f32::from(metrics.ui_font_px));
    let slot_l = row(fixed(NAV_CHEVRON_SLOT_PX), fixed(NAV_CHEVRON_SLOT_PX), no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::Center).with_overflow(clip);
    let chevron_slot = icon_btn(
        setup, NAV_CHEVRON_SLOT_PX, NAV_CHEVRON_SLOT_PX, rad.sm(), FONT_STATUS,
        Color::TRANSPARENT, colors.text_muted, ov_bg_fg(colors.active_surface, fg), None, TransitionSpec::fast(),
    )?;
    let chevron_spacer = intern(setup, StyleEntry::new().with_layout(slot_l).with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))))?;
    let child_indent = intern(setup, StyleEntry::new().with_layout(row(fixed(NAV_CHILD_INDENT_PX), fixed(NAV_CHEVRON_SLOT_PX), no_padding(), AlignItems::Center).with_overflow(clip)).with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))))?;
    let trigger_l = row(fixed(metrics.dropdown_width_px), fixed(metrics.dropdown_trigger_height_px), pad_lr(10.0, sp.s8().0), AlignItems::Center)
        .with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s6()).with_overflow(clip);
    let trig = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, open: bool| {
        let (b, hb) = if open { (colors.accent_fill, colors.accent_fill) } else { (colors.input_border, colors.border_hover) };
        let fs = if (label_px.0 - 13.0).abs() < 0.01 { FONT_STATUS } else { label_px };
        interactive(
            setup, trigger_l, paint_card(colors.input_bg, fg, b, Edges::all(Px(1.0)), rad.md(), fs),
            hover_active(ov_bg_border(colors.active_row, hb), Some(ov_bg(colors.active_surface))),
            CursorIcon::Pointer, Some(TransitionSpec::fast()),
        )
    };
    let trigger_label = intern(setup, StyleEntry::new().with_layout(row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_overflow(clip)).with_paint(PaintStyle::new().with_foreground(ColorVal::literal(fg)).with_font_size(label_px)))?;
    let trigger_chevron = intern(setup, StyleEntry::new().with_layout(row(fixed(14.0), fixed(14.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center).with_overflow(clip)).with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))))?;
    let popup_scrim = intern(setup, StyleEntry::new().with_layout(column(fixed(1.0), fixed(1.0), no_padding(), AlignItems::Start).with_overflow(clip)).with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))))?;
    let popup_card = elevated(
        setup,
        column(fixed(metrics.dropdown_width_px), Sizing::FitContent, Edges::all(sp.s4()), AlignItems::Stretch).with_gap(Px(2.0)).with_overflow(clip),
        colors.popup, fg, colors.popup_border, rad.md(), label_px, Elevation::Medium,
    )?;
    let opt = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, selected: bool| {
        interactive(
            setup,
            row(grow(), fixed(metrics.dropdown_option_height_px), pad_lr(sp.s6().0, sp.s8().0), AlignItems::Center).with_gap(sp.s6()).with_overflow(clip),
            paint_box(if selected { colors.active_surface } else { Color::TRANSPARENT }, fg, label_px).with_corner_radii(kpui::types::Corners::all(rad.sm())),
            hover_active(ov_bg_fg(colors.active_row, fg), Some(ov_bg_fg(colors.active_surface, fg))),
            CursorIcon::Pointer, Some(TransitionSpec::fast()),
        )
    };
    Ok(DropdownStyles {
        chevron_slot, chevron_spacer, child_indent,
        trigger: trig(setup, false)?, trigger_open: trig(setup, true)?,
        trigger_label, trigger_chevron, popup_scrim, popup_card,
        option_row: opt(setup, false)?, option_row_active: opt(setup, true)?,
        option_check: trigger_chevron,
    })
}
