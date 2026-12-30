// @author kongweiguang
#![deny(unsafe_code)]

//! Desktop IDE Settings dropdown trigger, anchored popup list, and sidebar chevron-slot styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec,
    ValueState,
};
use kpui::style::{
    AlignItems, Elevation, JustifyContent, Overflow, OverflowAxes, PaintOverride, PaintStyle,
    VariantSet,
};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::{self, FONT_STATUS};
use super::super::super::{column, fixed, grow, intern, no_padding, row};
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
    let (chevron_slot, chevron_spacer, child_indent) = register_nav_slots(setup, colors)?;
    let (trigger, trigger_open, trigger_label, trigger_chevron) =
        register_trigger_group(setup, colors, metrics)?;
    let (popup_scrim, popup_card) = register_popup_chrome(setup, colors, metrics)?;
    let option_row = register_option(setup, colors, false, metrics)?;
    let option_row_active = register_option(setup, colors, true, metrics)?;
    Ok(DropdownStyles {
        chevron_slot,
        chevron_spacer,
        child_indent,
        trigger,
        trigger_open,
        trigger_label,
        trigger_chevron,
        popup_scrim,
        popup_card,
        option_row,
        option_row_active,
        option_check: trigger_chevron,
    })
}

fn register_nav_slots(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let rad = tokens::radii();
    let clip = OverflowAxes::all(Overflow::Clip);
    let slot_layout = row(
        fixed(NAV_CHEVRON_SLOT_PX),
        fixed(NAV_CHEVRON_SLOT_PX),
        no_padding(),
        AlignItems::Center,
    )
    .with_justify_content(JustifyContent::Center)
    .with_overflow(clip);
    let chevron_slot = intern(
        setup,
        StyleEntry::new()
            .with_layout(slot_layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(rad.sm()))
                    .with_font_size(FONT_STATUS),
            )
            .with_variants(
                VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(colors.active_surface))
                        .with_foreground(ColorVal::literal(colors.text_body)),
                ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    let chevron_spacer = intern(
        setup,
        StyleEntry::new()
            .with_layout(slot_layout)
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))),
    )?;
    let child_indent = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(NAV_CHILD_INDENT_PX),
                    fixed(NAV_CHEVRON_SLOT_PX),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_overflow(clip),
            )
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))),
    )?;
    Ok((chevron_slot, chevron_spacer, child_indent))
}

fn register_trigger_group(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<(StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let clip = OverflowAxes::all(Overflow::Clip);
    let label_px = Px(f32::from(metrics.ui_font_px));
    let trigger_layout = row(
        fixed(metrics.dropdown_width_px),
        fixed(metrics.dropdown_trigger_height_px),
        Edges::new(Px(0.0), sp.s8(), Px(0.0), Px(10.0)),
        AlignItems::Center,
    )
    .with_justify_content(JustifyContent::SpaceBetween)
    .with_gap(sp.s6())
    .with_overflow(clip);
    let trigger = register_trigger(setup, colors, trigger_layout, false, label_px)?;
    let trigger_open = register_trigger(setup, colors, trigger_layout, true, label_px)?;
    let trigger_label = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::Grow {
                        weight: 1.0,
                        min: Some(Px(0.0)),
                        max: None,
                    },
                    Sizing::FitContent,
                    no_padding(),
                    AlignItems::Center,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(label_px),
            ),
    )?;
    let trigger_chevron = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(14.0), fixed(14.0), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center)
                    .with_overflow(clip),
            )
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))),
    )?;
    Ok((trigger, trigger_open, trigger_label, trigger_chevron))
}

fn register_popup_chrome(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<(StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let clip = OverflowAxes::all(Overflow::Clip);
    let popup_scrim = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    Sizing::Fixed(Px(1.0)),
                    Sizing::Fixed(Px(1.0)),
                    no_padding(),
                    AlignItems::Start,
                )
                .with_overflow(clip),
            )
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))),
    )?;
    let popup_card = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    fixed(metrics.dropdown_width_px),
                    Sizing::FitContent,
                    Edges::all(sp.s4()),
                    AlignItems::Stretch,
                )
                .with_gap(Px(2.0))
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.popup))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_elevation(Elevation::Medium)
                    .with_font_size(Px(f32::from(metrics.ui_font_px))),
            ),
    )?;
    Ok((popup_scrim, popup_card))
}

fn register_trigger(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    layout: kpui::prelude::LayoutStyle,
    open: bool,
    font_px: Px,
) -> Result<StyleId, RegisterError> {
    let border = if open {
        colors.accent_fill
    } else {
        colors.input_border
    };
    let hover_border = if open {
        colors.accent_fill
    } else {
        colors.border_hover
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(tokens::radii().md()))
                    .with_font_size(if (font_px.0 - 13.0).abs() < 0.01 { FONT_STATUS } else { font_px }),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_row))
                            .with_border_color(ColorVal::literal(hover_border)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

fn register_option(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
    metrics: tokens::UiScaleMetrics,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let bg = if selected {
        colors.active_surface
    } else {
        Color::TRANSPARENT
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(metrics.dropdown_option_height_px),
                    Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s6()),
                    AlignItems::Center,
                )
                .with_gap(sp.s6())
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(tokens::radii().sm()))
                    .with_font_size(Px(f32::from(metrics.ui_font_px))),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_row))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(colors.active_surface))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}
