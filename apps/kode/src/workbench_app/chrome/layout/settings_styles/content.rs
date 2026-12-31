// @author kongweiguang
#![deny(unsafe_code)]

//! Clipped content pane and compact button styles for Settings.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, TransitionSpec, ValueState,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, FontWeight, WhiteSpace};

use super::super::super::tokens::{self, FONT_STATUS, FONT_TITLE, PANEL_INSET, TIGHT_GAP};
use super::super::super::{column, container, fixed, grow_min_zero, intern, no_padding, row};
use super::super::spec::{
    clip_all, edges, hover_active, interactive, left_line, ov_bg, ov_bg_border, pad_lr, pad_vh,
    paint_card, text_role, ui_font,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

pub(super) struct ContentStyles {
    pub(super) main_col: StyleId,
    pub(super) section_card: StyleId,
    pub(super) setting_row: StyleId,
    pub(super) setting_row_highlighted: StyleId,
    pub(super) setting_text_col: StyleId,
    pub(super) setting_desc: StyleId,
    pub(super) grid_col: StyleId,
    pub(super) grid_row: StyleId,
    pub(super) control_col: StyleId,
    pub(super) compact_btn: StyleId,
    pub(super) compact_btn_active: StyleId,
    pub(super) quota_row: StyleId,
}

/// Registers content rows scaled to `metrics` (`12..=16 px`).
pub(super) fn register_content_for_metrics(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<ContentStyles, RegisterError> {
    let sp = tokens::spacing();
    let clip = clip_all();
    let fg = colors.text_body;
    let label_px = ui_font(metrics);
    let desc_px = if metrics.ui_font_px == 13 {
        label_px
    } else {
        Px((f32::from(metrics.ui_font_px) - 1.0).max(10.0))
    };

    let main_col = container(setup, column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, FONT_TITLE)?;
    let section_card = container(setup, column(grow_min_zero(), Sizing::FitContent, pad_vh(sp.s8().0, 0.0), AlignItems::Stretch).with_gap(PANEL_INSET).with_overflow(clip), colors.card, fg, label_px)?;
    let row_l = row(grow_min_zero(), Sizing::FitContent, pad_vh(sp.s6().0, 0.0), AlignItems::Center)
        .with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s16()).with_overflow(clip);
    let setting_row = container(setup, row_l, Color::TRANSPARENT, fg, label_px)?;
    let setting_row_highlighted = intern(
        setup,
        StyleEntry::new()
            .with_layout(row_l)
            .with_paint(paint_card(colors.active_surface, fg, colors.accent_fill, left_line(2.0), tokens::radii().sm(), tokens::font_scale().sm())),
    )?;
    let setting_text_col = container(setup, column(grow_min_zero(), Sizing::FitContent, edges(0.0, sp.s16().0, 0.0, 0.0), AlignItems::Stretch).with_gap(TIGHT_GAP).with_overflow(clip), Color::TRANSPARENT, fg, label_px)?;
    let setting_desc = text_role(setup, colors.text_dim, desc_px, FontWeight::NORMAL, WhiteSpace::Normal, false)?;
    let grid_col = container(setup, column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_gap(sp.s6()).with_overflow(clip), Color::TRANSPARENT, fg, label_px)?;
    let grid_row = container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(sp.s6()).with_overflow(clip), Color::TRANSPARENT, fg, label_px)?;
    let control_col = container(setup, column(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::End).with_gap(sp.s6()).with_overflow(clip), Color::TRANSPARENT, fg, label_px)?;
    let quota_row = container(
        setup,
        row(grow_min_zero(), fixed(metrics.settings_quota_row_height_px), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s8()).with_overflow(clip),
        Color::TRANSPARENT, colors.text_muted, label_px,
    )?;
    let compact_btn = compact_button_style(setup, colors, false, Sizing::FitContent, metrics.settings_segment_height_px, 12.0)?;
    let compact_btn_active = compact_button_style(setup, colors, true, Sizing::FitContent, metrics.settings_segment_height_px, 12.0)?;
    Ok(ContentStyles {
        main_col, section_card, setting_row, setting_row_highlighted, setting_text_col,
        setting_desc, grid_col, grid_row, control_col, compact_btn, compact_btn_active, quota_row,
    })
}

/// Builds a clipped flexible button style for header actions and compact bars.
pub(super) fn compact_button_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
    width: Sizing,
    height_px: f32,
    pad_x: f32,
) -> Result<StyleId, RegisterError> {
    let (bg, fg, border, hover_bg, hover_border, active_bg) = if active {
        (colors.accent_fill, Color::WHITE, colors.accent_fill, colors.accent_hover, colors.accent_hover, colors.accent_active)
    } else {
        (colors.input_bg, colors.text_body, colors.input_border, colors.active_row, colors.border_hover, colors.active_surface)
    };
    let layout = row(width, fixed(height_px), pad_lr(pad_x, pad_x), AlignItems::Center)
        .with_justify_content(JustifyContent::Center)
        .with_gap(tokens::spacing().s6())
        .with_overflow(clip_all());
    interactive(
        setup,
        layout,
        paint_card(bg, fg, border, Edges::all(Px(1.0)), tokens::radii().md(), FONT_STATUS),
        hover_active(ov_bg_border(hover_bg, hover_border), Some(ov_bg(active_bg))),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )
}
