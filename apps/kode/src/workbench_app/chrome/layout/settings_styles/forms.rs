// @author kongweiguang
#![deny(unsafe_code)]

//! Classic left-aligned form rows, inline section rules, checkboxes, and sidebar text styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId,
    ValueState, VariantSet,
};
use kpui::style::{
    AlignItems, JustifyContent, Overflow, OverflowAxes, PaintOverride, PaintStyle, WhiteSpace,
};
use kpui::types::{Color, Corners, FontWeight, StateMask};

use super::super::super::tokens;
use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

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

/// Registers sidebar typography, inline rules, checkboxes, and left-aligned form styles.
pub(super) fn register_form_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<FormStyles, RegisterError> {
    let font_px = ui_font(metrics);
    let desc_px = Px((font_px.0 - 1.5).max(10.5));
    let (search_wrap, section_header_row, section_rule, form_row, form_label_col, form_control_col, form_desc_indent) =
        register_form_containers(setup, colors, font_px, desc_px)?;
    let (checkbox_row, checkbox_box_off, checkbox_box_on) =
        register_checkbox(setup, colors, font_px)?;
    Ok(FormStyles {
        search_wrap,
        nav_cat_text: nowrap_text(setup, colors.text_body, font_px, FontWeight::BOLD)?,
        nav_cat_text_active: nowrap_text(setup, Color::WHITE, font_px, FontWeight::BOLD)?,
        nav_page_text: nowrap_text(setup, colors.text_body, font_px, FontWeight::NORMAL)?,
        nav_page_text_active: nowrap_text(setup, Color::WHITE, font_px, FontWeight::NORMAL)?,
        section_header_row,
        section_title: nowrap_text(setup, colors.text_body, font_px, FontWeight::BOLD)?,
        section_rule,
        form_row,
        form_label_col,
        form_label: nowrap_text(setup, colors.text_body, font_px, FontWeight::NORMAL)?,
        form_control_col,
        form_desc: wrap_text(setup, colors.text_dim, desc_px, FontWeight::NORMAL)?,
        form_desc_indent,
        checkbox_row,
        checkbox_box_off,
        checkbox_box_on,
        checkbox_label: wrap_text(setup, colors.text_body, font_px, FontWeight::NORMAL)?,
    })
}

type FormContainers = (StyleId, StyleId, StyleId, StyleId, StyleId, StyleId, StyleId);

fn register_form_containers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
    desc_px: Px,
) -> Result<FormContainers, RegisterError> {
    let sp = tokens::spacing();
    let clip = OverflowAxes::all(Overflow::Clip);
    let search_wrap = container(
        setup,
        row(grow(), Sizing::FitContent, Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()), AlignItems::Center),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let section_header_row = container(
        setup,
        row(grow_min_zero(), Sizing::FitContent, Edges::new(Px(8.0), Px(0.0), Px(4.0), Px(0.0)), AlignItems::Center)
            .with_gap(sp.s8()),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let section_rule = container(
        setup,
        row(grow_min_zero(), fixed(1.0), no_padding(), AlignItems::Center),
        colors.divider,
        Color::TRANSPARENT,
        font_px,
    )?;
    let form_row = container(
        setup,
        row(grow_min_zero(), Sizing::FitContent, Edges::new(Px(3.0), Px(0.0), Px(3.0), Px(0.0)), AlignItems::Center)
            .with_gap(sp.s8())
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let form_label_col = container(
        setup,
        row(fixed(136.0), Sizing::FitContent, no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::End)
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let form_control_col = container(
        setup,
        column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Start)
            .with_gap(Px(3.0))
            .with_overflow(clip),
        Color::TRANSPARENT,
        colors.text_body,
        font_px,
    )?;
    let form_desc_indent = container(
        setup,
        row(grow_min_zero(), Sizing::FitContent, Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(24.0)), AlignItems::Center),
        Color::TRANSPARENT,
        colors.text_dim,
        desc_px,
    )?;
    Ok((search_wrap, section_header_row, section_rule, form_row, form_label_col, form_control_col, form_desc_indent))
}

fn register_checkbox(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    font_px: Px,
) -> Result<(StyleId, StyleId, StyleId), RegisterError> {
    let checkbox_row = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    Sizing::FitContent,
                    Edges::new(Px(2.0), Px(0.0), Px(2.0), Px(0.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(8.0)),
            )
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)))
            .with_cursor(CursorIcon::Pointer),
    )?;
    let [cr, cg, cb, _] = colors.card.to_rgba8_premul();
    let is_dark = u16::from(cr) + u16::from(cg) + u16::from(cb) < 384;
    // Keep unchecked checkbox borders above 3.0:1 non-text contrast on light modal surfaces.
    let unchecked_border = if is_dark {
        colors.input_border
    } else {
        kpui::kit::mix(colors.text_muted, colors.input_border, 0.65)
    };
    let box_off = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(16.0), fixed(16.0), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(unchecked_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(3.0))),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover)),
            ))
            .with_cursor(CursorIcon::Pointer),
    )?;
    let box_on = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(16.0), fixed(16.0), no_padding(), AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.accent_fill))
                    .with_foreground(ColorVal::literal(Color::WHITE))
                    .with_border_color(ColorVal::literal(colors.accent_fill))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(3.0)))
                    .with_font_size(font_px),
            )
            .with_cursor(CursorIcon::Pointer),
    )?;
    Ok((checkbox_row, box_off, box_on))
}

pub(super) fn ui_font(metrics: tokens::UiScaleMetrics) -> Px {
    if metrics.ui_font_px == 13 {
        tokens::font_scale().sm()
    } else {
        Px(f32::from(metrics.ui_font_px))
    }
}

pub(super) fn nowrap_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: Color,
    font_size: Px,
    weight: FontWeight,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(fg))
                .with_font_size(font_size)
                .with_font_weight(weight)
                .with_white_space(WhiteSpace::NoWrap),
        ),
    )
}

pub(super) fn wrap_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: Color,
    font_size: Px,
    weight: FontWeight,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(grow_min_zero())
                    .with_height(Sizing::FitContent),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(fg))
                    .with_font_size(font_size)
                    .with_font_weight(weight)
                    .with_white_space(WhiteSpace::Normal),
            ),
    )
}
