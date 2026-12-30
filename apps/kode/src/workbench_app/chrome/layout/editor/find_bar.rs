// @author kongweiguang
#![deny(unsafe_code)]

//! Docked full-width Find & Replace bar styles rendered directly under the editor tab bar.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::{self, DIVIDER_PX, PANEL_INSET};
use super::super::super::{column, fixed, grow_min_zero, intern, no_padding, row};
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
#[allow(clippy::too_many_lines, reason = "Flat style registrations for docked find bar")]
pub(super) fn register_docked_find_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockedFindBarStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let bottom_divider = Edges::new(Px(0.0), Px(0.0), DIVIDER_PX, Px(0.0));
    let top_divider = Edges::new(DIVIDER_PX, Px(0.0), Px(0.0), Px(0.0));

    let root = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    grow_min_zero(),
                    Sizing::FitContent,
                    no_padding(),
                    AlignItems::Stretch,
                )
                .with_flex_shrink(0.0)
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.dock))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(bottom_divider)
                    .with_font_size(fs.sm()),
            ),
    )?;
    let find_row = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow_min_zero(),
                    fixed(FIND_DOCKED_SINGLE_H),
                    Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET),
                    AlignItems::Center,
                )
                .with_gap(sp.s6())
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(fs.sm()),
            ),
    )?;
    let replace_row = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow_min_zero(),
                    fixed(FIND_DOCKED_REPLACE_H),
                    Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET),
                    AlignItems::Center,
                )
                .with_gap(sp.s6())
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(top_divider)
                    .with_font_size(fs.sm()),
            ),
    )?;
    let error_row = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow_min_zero(),
                    fixed(FIND_INPUT_H),
                    Edges::new(Px(0.0), PANEL_INSET, Px(0.0), Px(PANEL_INSET.0 + FIND_LEADING_SLOT_W + sp.s6().0)),
                    AlignItems::Center,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.err))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(top_divider)
                    .with_font_size(fs.xs()),
            ),
    )?;
    let leading_slot = intern(
        setup,
        StyleEntry::new().with_layout(
            row(
                fixed(FIND_LEADING_SLOT_W),
                fixed(FIND_INPUT_H),
                no_padding(),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::Center)
            .with_flex_shrink(0.0),
        ),
    )?;
    let input = register_input_style(setup, colors, colors.input_border)?;
    let input_focused = register_input_style(setup, colors, colors.accent)?;
    let chip = register_chip_style(setup, colors, false)?;
    let chip_active = register_chip_style(setup, colors, true)?;
    let action_btn = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(FIND_INPUT_H),
                    Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center)
                .with_flex_shrink(0.0),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.card_elevated))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.input_border))
                    .with_border_widths(Edges::all(DIVIDER_PX))
                    .with_corner_radii(Corners::all(rad.sm()))
                    .with_font_size(fs.xs()),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new().with_background(ColorVal::literal(colors.hover_row)),
            ))
            .with_cursor(CursorIcon::Pointer),
    )?;
    Ok(DockedFindBarStyles {
        root,
        find_row,
        replace_row,
        input,
        input_focused,
        leading_slot,
        chip,
        chip_active,
        action_btn,
        error_row,
    })
}

fn register_input_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    border: Color,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow_min_zero(),
                    fixed(FIND_INPUT_H),
                    Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                    AlignItems::Center,
                )
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(DIVIDER_PX))
                    .with_corner_radii(Corners::all(rad.sm()))
                    .with_font_size(fs.sm()),
            )
            .with_cursor(CursorIcon::Text),
    )
}

fn register_chip_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let (bg, fg, border) = if active {
        (colors.accent_soft, colors.accent, colors.accent)
    } else {
        (Color::TRANSPARENT, colors.text_muted, Color::TRANSPARENT)
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(FIND_INPUT_H),
                    Edges::new(Px(0.0), sp.s4(), Px(0.0), sp.s4()),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center)
                .with_flex_shrink(0.0),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(bg))
                    .with_foreground(ColorVal::literal(fg))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(DIVIDER_PX))
                    .with_corner_radii(Corners::all(rad.sm()))
                    .with_font_size(fs.xs()),
            )
            .with_variants(VariantSet::new().with_rule(
                StateMask::HOVER,
                PaintOverride::new()
                    .with_background(ColorVal::literal(if active {
                        colors.accent_soft
                    } else {
                        colors.hover_row
                    }))
                    .with_foreground(ColorVal::literal(if active {
                        colors.accent
                    } else {
                        colors.text_body
                    })),
            ))
            .with_cursor(CursorIcon::Pointer),
    )
}
