// @author kongweiguang
#![deny(unsafe_code)]

//! Docked full-width Find & Replace bar styles rendered directly under the editor tab bar.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, CursorIcon, Edges, Px, Sizing, StyleEntry, StyleId, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, StateMask};

use super::super::super::tokens::{self, DIVIDER_PX, PANEL_INSET};
use super::super::super::{column, container, fixed, grow_min_zero, intern, no_padding, row};
use super::super::spec::{
    bordered, bottom_line, clip_all, interactive, ov_bg, ov_bg_fg, pad_lr, paint_card, top_line,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Height of the primary Find row inside the docked top bar (`32px`).
pub(crate) const FIND_DOCKED_SINGLE_H: f32 = 32.0;
/// Height of the secondary Replace row inside the docked top bar (`30px`, total `62px`).
pub(crate) const FIND_DOCKED_REPLACE_H: f32 = 30.0;
/// Height of the recessed Find / Replace text input container (`22px`).
const FIND_INPUT_H: f32 = 22.0;
/// Width of the leading search-icon column so Find and Replace inputs align vertically.
pub(crate) const FIND_LEADING_SLOT_W: f32 = 16.0;

/// Style bundle for the docked full-width editor Find & Replace bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DockedFindBarStyles {
    pub(crate) root: StyleId,
    pub(crate) find_row: StyleId,
    pub(crate) replace_row: StyleId,
    pub(crate) input: StyleId,
    pub(crate) input_focused: StyleId,
    pub(crate) leading_slot: StyleId,
    pub(crate) chip: StyleId,
    pub(crate) chip_active: StyleId,
    pub(crate) action_btn: StyleId,
    pub(crate) error_row: StyleId,
}

/// Registers every style required by the docked full-width Find & Replace bar.
pub(super) fn register_docked_find_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockedFindBarStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = clip_all();
    let root = bordered(
        setup,
        column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch)
            .with_flex_shrink(0.0)
            .with_overflow(clip),
        colors.dock, colors.text_body, colors.divider, bottom_line(DIVIDER_PX.0), Px(0.0), fs.sm(),
    )?;
    let find_row = container(
        setup,
        row(grow_min_zero(), fixed(FIND_DOCKED_SINGLE_H), pad_lr(PANEL_INSET.0, PANEL_INSET.0), AlignItems::Center)
            .with_gap(sp.s6()).with_overflow(clip),
        Color::TRANSPARENT, colors.text_body, fs.sm(),
    )?;
    let replace_row = bordered(
        setup,
        row(grow_min_zero(), fixed(FIND_DOCKED_REPLACE_H), pad_lr(PANEL_INSET.0, PANEL_INSET.0), AlignItems::Center)
            .with_gap(sp.s6()).with_overflow(clip),
        Color::TRANSPARENT, colors.text_body, colors.divider, top_line(DIVIDER_PX.0), Px(0.0), fs.sm(),
    )?;
    let error_row = bordered(
        setup,
        row(grow_min_zero(), fixed(FIND_INPUT_H), pad_lr(PANEL_INSET.0 + FIND_LEADING_SLOT_W + sp.s6().0, PANEL_INSET.0), AlignItems::Center)
            .with_overflow(clip),
        Color::TRANSPARENT, colors.err, colors.divider, top_line(DIVIDER_PX.0), Px(0.0), fs.xs(),
    )?;
    let leading_slot = intern(
        setup,
        StyleEntry::new().with_layout(
            row(fixed(FIND_LEADING_SLOT_W), fixed(FIND_INPUT_H), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center)
                .with_flex_shrink(0.0),
        ),
    )?;
    let input_style = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, border| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(row(grow_min_zero(), fixed(FIND_INPUT_H), pad_lr(sp.s8().0, sp.s8().0), AlignItems::Center).with_overflow(clip))
                .with_paint(paint_card(colors.input_bg, colors.text_body, border, Edges::all(DIVIDER_PX), rad.sm(), fs.sm()))
                .with_cursor(CursorIcon::Text),
        )
    };
    let chip_style = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, active: bool| {
        let (bg, fg, border, h_bg, h_fg) = if active {
            (colors.accent_soft, colors.accent, colors.accent, colors.accent_soft, colors.accent)
        } else {
            (Color::TRANSPARENT, colors.text_muted, Color::TRANSPARENT, colors.hover_row, colors.text_body)
        };
        interactive(
            setup,
            row(Sizing::FitContent, fixed(FIND_INPUT_H), pad_lr(sp.s4().0, sp.s4().0), AlignItems::Center)
                .with_justify_content(JustifyContent::Center).with_flex_shrink(0.0),
            paint_card(bg, fg, border, Edges::all(DIVIDER_PX), rad.sm(), fs.xs()),
            VariantSet::new().with_rule(StateMask::HOVER, ov_bg_fg(h_bg, h_fg)),
            CursorIcon::Pointer, None,
        )
    };
    let action_btn = interactive(
        setup,
        row(Sizing::FitContent, fixed(FIND_INPUT_H), pad_lr(sp.s8().0, sp.s8().0), AlignItems::Center)
            .with_justify_content(JustifyContent::Center).with_flex_shrink(0.0),
        paint_card(colors.card_elevated, colors.text_body, colors.input_border, Edges::all(DIVIDER_PX), rad.sm(), fs.xs()),
        VariantSet::new().with_rule(StateMask::HOVER, ov_bg(colors.hover_row)),
        CursorIcon::Pointer, None,
    )?;
    Ok(DockedFindBarStyles {
        root, find_row, replace_row,
        input: input_style(setup, colors.input_border)?,
        input_focused: input_style(setup, colors.accent)?,
        leading_slot,
        chip: chip_style(setup, false)?,
        chip_active: chip_style(setup, true)?,
        action_btn, error_row,
    })
}
