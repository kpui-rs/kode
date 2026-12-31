// @author kongweiguang
#![deny(unsafe_code)]

//! Classic left-aligned form rows, checkboxes, sidebar text, and numeric stepper styles for Settings.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, FontWeight, StateMask, WhiteSpace};

use super::super::super::tokens;
use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::super::spec::{
    clip_all, edges, hover_active, interactive, is_dark, ov_bg, ov_bg_border, pad_lr, pad_vh,
    paint_card, text_role, ui_font,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Fixed width for the `-` and `+` stepper buttons (`28 + 4 + 64 + 4 + 28 = 128 px`).
pub(crate) const STEPPER_BTN_WIDTH_PX: f32 = 28.0;
/// Fixed width for the centered numeric readout input (fits `24 px` with balanced padding).
pub(crate) const STEPPER_INPUT_WIDTH_PX: f32 = 64.0;
/// Horizontal gap between the stepper buttons and the numeric readout box.
pub(crate) const STEPPER_GAP_PX: f32 = 4.0;

/// Style handles for a compact right-aligned `- [ value ] +` stepper control.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StepperStyles {
    pub(crate) row: StyleId,
    pub(crate) btn: StyleId,
    pub(crate) input: StyleId,
    pub(crate) input_active: StyleId,
}

/// Classic left-aligned form styles shared across non-Plugin Settings pages.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FormStyles {
    pub(crate) search_wrap: StyleId,
    pub(crate) nav_cat_text: StyleId,
    pub(crate) nav_cat_text_active: StyleId,
    pub(crate) nav_page_text: StyleId,
    pub(crate) nav_page_text_active: StyleId,
    pub(crate) section_header_row: StyleId,
    pub(crate) section_title: StyleId,
    pub(crate) section_rule: StyleId,
    pub(crate) form_row: StyleId,
    pub(crate) form_label_col: StyleId,
    pub(crate) form_label: StyleId,
    pub(crate) form_control_col: StyleId,
    pub(crate) form_desc: StyleId,
    pub(crate) form_desc_indent: StyleId,
    pub(crate) checkbox_row: StyleId,
    pub(crate) checkbox_box_off: StyleId,
    pub(crate) checkbox_box_on: StyleId,
    pub(crate) checkbox_label: StyleId,
}

/// Registers sidebar typography, inline rules, checkboxes, forms, and numeric stepper styles.
#[allow(clippy::too_many_lines, reason = "Flat table registering all Settings form and stepper styles")]
pub(super) fn register_form_and_stepper(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<(FormStyles, StepperStyles), RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let clip = clip_all();
    let font_px = ui_font(metrics);
    let desc_px = Px((font_px.0 - 1.5).max(10.5));
    let fg = colors.text_body;
    let nw = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, c, s, w| {
        text_role(setup, c, s, w, WhiteSpace::NoWrap, false)
    };
    let wr = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, c, s, w| {
        text_role(setup, c, s, w, WhiteSpace::Normal, false)
    };

    let checkbox_row = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(Sizing::FitContent, Sizing::FitContent, pad_vh(2.0, 0.0), AlignItems::Center).with_gap(Px(8.0)))
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)))
            .with_cursor(CursorIcon::Pointer),
    )?;
    // Keep unchecked checkbox borders above 3.0:1 non-text contrast on light modal surfaces.
    let unchecked_border = if is_dark(colors.card) {
        colors.input_border
    } else {
        kpui::kit::mix(colors.text_muted, colors.input_border, 0.65)
    };
    let checkbox_box_off = interactive(
        setup,
        row(fixed(16.0), fixed(16.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center),
        paint_card(colors.input_bg, fg, unchecked_border, Edges::all(Px(1.0)), Px(3.0), font_px),
        VariantSet::new().with_rule(StateMask::HOVER, PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover))),
        CursorIcon::Pointer, None,
    )?;
    let checkbox_box_on = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(fixed(16.0), fixed(16.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center))
            .with_paint(paint_card(colors.accent_fill, Color::WHITE, colors.accent_fill, Edges::all(Px(1.0)), Px(3.0), font_px))
            .with_cursor(CursorIcon::Pointer),
    )?;

    let form = FormStyles {
        search_wrap: container(setup, row(grow(), Sizing::FitContent, pad_lr(sp.s8().0, sp.s8().0), AlignItems::Center), Color::TRANSPARENT, fg, font_px)?,
        nav_cat_text: nw(setup, fg, font_px, FontWeight::BOLD)?,
        nav_cat_text_active: nw(setup, Color::WHITE, font_px, FontWeight::BOLD)?,
        nav_page_text: nw(setup, fg, font_px, FontWeight::NORMAL)?,
        nav_page_text_active: nw(setup, Color::WHITE, font_px, FontWeight::NORMAL)?,
        section_header_row: container(setup, row(grow_min_zero(), Sizing::FitContent, edges(8.0, 0.0, 4.0, 0.0), AlignItems::Center).with_gap(sp.s8()), Color::TRANSPARENT, fg, font_px)?,
        section_title: nw(setup, fg, font_px, FontWeight::BOLD)?,
        section_rule: container(setup, row(grow_min_zero(), fixed(1.0), no_padding(), AlignItems::Center), colors.divider, Color::TRANSPARENT, font_px)?,
        form_row: container(setup, row(grow_min_zero(), Sizing::FitContent, pad_vh(3.0, 0.0), AlignItems::Center).with_gap(sp.s8()).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        form_label_col: container(setup, row(fixed(136.0), Sizing::FitContent, no_padding(), AlignItems::Center).with_justify_content(JustifyContent::End).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        form_label: nw(setup, fg, font_px, FontWeight::NORMAL)?,
        form_control_col: container(setup, column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Start).with_gap(Px(3.0)).with_overflow(clip), Color::TRANSPARENT, fg, font_px)?,
        form_desc: wr(setup, colors.text_dim, desc_px, FontWeight::NORMAL)?,
        form_desc_indent: container(setup, row(grow_min_zero(), Sizing::FitContent, pad_lr(24.0, 0.0), AlignItems::Center), Color::TRANSPARENT, colors.text_dim, desc_px)?,
        checkbox_row,
        checkbox_box_off,
        checkbox_box_on,
        checkbox_label: wr(setup, fg, font_px, FontWeight::NORMAL)?,
    };

    // Numeric stepper
    let sh = metrics.settings_search_height_px;
    let stepper_row = container(
        setup,
        row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(Px(STEPPER_GAP_PX)).with_overflow(clip),
        Color::TRANSPARENT, fg, font_px,
    )?;
    let stepper_btn = interactive(
        setup,
        row(fixed(STEPPER_BTN_WIDTH_PX), fixed(sh), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center).with_overflow(clip),
        paint_card(colors.input_bg, fg, colors.input_border, Edges::all(Px(1.0)), rad.md(), font_px),
        hover_active(ov_bg_border(colors.active_row, colors.border_hover), Some(ov_bg(colors.active_surface))),
        CursorIcon::Pointer, Some(TransitionSpec::fast()),
    )?;
    let stepper_in = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, active: bool| {
        let mut entry = StyleEntry::new()
            .with_layout(row(fixed(STEPPER_INPUT_WIDTH_PX), fixed(sh), pad_lr(6.0, 6.0), AlignItems::Center).with_justify_content(JustifyContent::Center).with_overflow(clip))
            .with_paint(paint_card(colors.input_bg, fg, if active { colors.accent } else { colors.input_border }, Edges::all(Px(1.0)), rad.md(), font_px))
            .with_cursor(CursorIcon::Text)
            .with_transition(TransitionSpec::fast());
        if !active {
            entry = entry.with_variants(VariantSet::new().with_rule(StateMask::HOVER, PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover))));
        }
        intern(setup, entry)
    };
    Ok((form, StepperStyles { row: stepper_row, btn: stepper_btn, input: stepper_in(setup, false)?, input_active: stepper_in(setup, true)? }))
}
