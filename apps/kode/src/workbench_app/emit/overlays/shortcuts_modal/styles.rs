// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 8.5 style registration for the searchable Shortcut Cheat Sheet modal.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::tokens::{FontScale, RadiusScale, SpacingScale};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use crate::workbench_app::chrome::{column, grow, row, tokens};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered Wave 8.5 style bundle for the Shortcut Cheat Sheet modal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShortcutsModalStyles {
    pub(crate) card: StyleId,
    pub(crate) search_box: StyleId,
    pub(crate) category_header: StyleId,
    pub(crate) row: StyleId,
    pub(crate) row_ink: StyleId,
    pub(crate) chord_pill: StyleId,
    pub(crate) close_btn: StyleId,
}

impl ShortcutsModalStyles {
    /// Registers interactive modal styles using Wave 8.5 transitions and cursors.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let sp = SpacingScale::default();
        let rad = RadiusScale::default();
        let fs = FontScale::default();
        let card = intern_modal_card(setup, colors)?;
        let search_box = intern_search_box(setup, colors)?;
        let category_header = intern_paint_row(
            setup,
            grow(),
            tokens::SHORTCUTS_HEADER_HEIGHT,
            Edges::new(sp.s4(), sp.s4(), tokens::TIGHT_GAP, sp.s4()),
            PaintStyle::new()
                .with_foreground(ColorVal::literal(colors.accent))
                .with_font_size(tokens::FONT_STATUS),
        )?;
        let row_style = intern_hover_row(setup, colors)?;
        let row_ink = intern_style(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::INHERIT)
                    .with_font_size(fs.sm()),
            ),
        )?;
        let chord_pill = intern_paint_row(
            setup,
            Sizing::FitContent,
            sp.s20(),
            Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()),
            PaintStyle::new()
                .with_background(ColorVal::literal(colors.dock))
                .with_foreground(ColorVal::literal(colors.text_muted))
                .with_border_color(ColorVal::literal(colors.input_border))
                .with_border_widths(Edges::all(Px(1.0)))
                .with_corner_radii(Corners::all(rad.sm()))
                .with_font_size(fs.xs()),
        )?;
        let close_btn = intern_close_button(setup, colors)?;
        Ok(Self {
            card,
            search_box,
            category_header,
            row: row_style,
            row_ink,
            chord_pill,
            close_btn,
        })
    }
}

fn intern_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    entry: StyleEntry,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(entry)
        .map_err(|_| RegisterError::RegistryFull)
}

fn intern_paint_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    width: Sizing,
    height: Px,
    padding: Edges<Px>,
    paint: PaintStyle,
) -> Result<StyleId, RegisterError> {
    intern_style(
        setup,
        StyleEntry::new()
            .with_layout(row(
                width,
                Sizing::Fixed(height),
                padding,
                AlignItems::Center,
            ))
            .with_paint(paint),
    )
}

fn intern_modal_card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = SpacingScale::default();
    intern_style(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    Sizing::Fixed(tokens::SHORTCUTS_CARD_WIDTH),
                    Sizing::MinMax {
                        min: tokens::SHORTCUTS_CARD_MIN_H,
                        max: tokens::SHORTCUTS_CARD_MAX_H,
                    },
                    Edges::all(tokens::SHORTCUTS_CARD_PAD),
                    AlignItems::Stretch,
                )
                .with_gap(sp.s8()),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.popup))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(tokens::PANEL_INSET))
                    .with_font_size(tokens::FONT_TITLE),
            ),
    )
}

fn intern_search_box(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = SpacingScale::default();
    let rad = RadiusScale::default();
    let fs = FontScale::default();
    intern_style(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    Sizing::Fixed(tokens::SHORTCUTS_SEARCH_HEIGHT),
                    Edges::new(Px(0.0), tokens::PANEL_INSET, Px(0.0), tokens::PANEL_INSET),
                    AlignItems::Center,
                )
                .with_gap(sp.s8()),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.input_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.input_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_font_size(fs.sm()),
            )
            .with_cursor(CursorIcon::Text)
            .with_transition(TransitionSpec::fast()),
    )
}

fn intern_hover_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = SpacingScale::default();
    let rad = RadiusScale::default();
    let fs = FontScale::default();
    let variants = VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new().with_background(ColorVal::literal(colors.hover_row)),
    );
    intern_style(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    Sizing::Fixed(sp.s24()),
                    Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::SpaceBetween),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(rad.sm()))
                    .with_font_size(fs.sm()),
            )
            .with_variants(variants)
            .with_transition(TransitionSpec::fast()),
    )
}

fn intern_close_button(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = SpacingScale::default();
    let variants = VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new()
            .with_background(ColorVal::literal(colors.hover_row))
            .with_foreground(ColorVal::literal(colors.selection_fg)),
    );
    intern_style(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::Fixed(sp.s24()),
                    Sizing::Fixed(sp.s24()),
                    Edges::all(Px(0.0)),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(tokens::CONTROL_GAP)),
            )
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}
