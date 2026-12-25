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

use crate::workbench_app::chrome::{column, grow, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

const STEP_2: Px = Px(2.0); // TOKEN-ALLOW: sub-4px compact modal spacing
const STEP_5: Px = Px(5.0); // TOKEN-ALLOW: intermediate corner radius between s4 and s6
const STEP_10: Px = Px(10.0); // TOKEN-ALLOW: intermediate radius/padding between s8 and s12
const STEP_14: Px = Px(14.0); // TOKEN-ALLOW: intermediate modal card padding
const FONT_HEADER: Px = Px(11.5); // TOKEN-ALLOW: compact modal category header size
const FONT_TITLE: Px = Px(12.5); // TOKEN-ALLOW: compact modal card title size
const HEADER_HEIGHT: Px = Px(22.0); // TOKEN-ALLOW: category header row height
const SEARCH_HEIGHT: Px = Px(30.0); // TOKEN-ALLOW: search input row height
const CARD_WIDTH: Px = Px(580.0); // TOKEN-ALLOW: shortcut cheat sheet modal width
const CARD_MIN_H: Px = Px(240.0); // TOKEN-ALLOW: shortcut cheat sheet min height
const CARD_MAX_H: Px = Px(540.0); // TOKEN-ALLOW: shortcut cheat sheet max height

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
            HEADER_HEIGHT,
            Edges::new(sp.s4(), sp.s4(), STEP_2, sp.s4()),
            PaintStyle::new()
                .with_foreground(ColorVal::literal(colors.accent))
                .with_font_size(FONT_HEADER),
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
                    Sizing::Fixed(CARD_WIDTH),
                    Sizing::MinMax {
                        min: CARD_MIN_H,
                        max: CARD_MAX_H,
                    },
                    Edges::all(STEP_14),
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
                    .with_corner_radii(Corners::all(STEP_10))
                    .with_font_size(FONT_TITLE),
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
                    Sizing::Fixed(SEARCH_HEIGHT),
                    Edges::new(Px(0.0), STEP_10, Px(0.0), STEP_10),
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
                    .with_corner_radii(Corners::all(STEP_5)),
            )
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}
