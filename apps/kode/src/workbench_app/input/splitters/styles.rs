// @author kongweiguang
#![deny(unsafe_code)]

//! Pre-registered Wave 8.5 splitter handle and 1px center divider styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintOverride, PaintStyle, Px,
    Sizing, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, StateMask};

use super::{SPLITTER_HIT_PX, SPLITTER_LINE_PX};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered 4px hit handles and crisp 1px center divider styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SplitterStyles {
    pub(crate) vertical_hit: StyleId,
    pub(crate) vertical_line: StyleId,
    pub(crate) horizontal_hit: StyleId,
    pub(crate) horizontal_line: StyleId,
}

impl SplitterStyles {
    /// Registers vertical and horizontal splitter styles using Wave 8.5 cursors and transitions.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let vertical_hit = register_hit_style(setup, colors, true)?;
        let horizontal_hit = register_hit_style(setup, colors, false)?;
        let vertical_line = register_line_style(setup, true)?;
        let horizontal_line = register_line_style(setup, false)?;
        Ok(Self {
            vertical_hit,
            vertical_line,
            horizontal_hit,
            horizontal_line,
        })
    }
}

/// Builds the declarative hit-handle style carrying `EwResize` / `NsResize` hover cursors.
pub(super) fn hit_style_entry(colors: ThemeColors, vertical_bar: bool) -> StyleEntry {
    let (width, height, display, cursor) = if vertical_bar {
        (
            Sizing::Fixed(Px(SPLITTER_HIT_PX)),
            Sizing::Grow { weight: 1.0, min: Some(Px(0.0)), max: None },
            DisplayMode::FlexRow,
            CursorIcon::EwResize,
        )
    } else {
        (
            Sizing::Grow { weight: 1.0, min: Some(Px(0.0)), max: None },
            Sizing::Fixed(Px(SPLITTER_HIT_PX)),
            DisplayMode::FlexCol,
            CursorIcon::NsResize,
        )
    };
    StyleEntry::new()
        .with_layout(
            LayoutStyle::new()
                .with_display(display)
                .with_width(width)
                .with_height(height)
                .with_align_items(AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
        )
        .with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(Color::TRANSPARENT))
                .with_foreground(ColorVal::literal(colors.divider)),
        )
        .with_variants(
            VariantSet::new()
                .with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(colors.accent_soft))
                        .with_foreground(ColorVal::literal(colors.accent)),
                )
                .with_rule(
                    StateMask::ACTIVE,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(colors.accent_soft))
                        .with_foreground(ColorVal::literal(colors.accent_active)),
                ),
        )
        .with_cursor(cursor)
        .with_transition(TransitionSpec::fast())
}

/// Registers a 4px hit handle whose foreground drives the child 1px divider accent color.
fn register_hit_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    vertical_bar: bool,
) -> Result<StyleId, RegisterError> {
    intern(setup, hit_style_entry(colors, vertical_bar))
}

/// Registers the 1px center divider inheriting its color from the parent hit handle foreground.
fn register_line_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    vertical_bar: bool,
) -> Result<StyleId, RegisterError> {
    let (width, height, border_widths) = if vertical_bar {
        (
            Sizing::Fixed(Px(SPLITTER_LINE_PX)),
            Sizing::Grow {
                weight: 1.0,
                min: Some(Px(0.0)),
                max: None,
            },
            Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(SPLITTER_LINE_PX)),
        )
    } else {
        (
            Sizing::Grow {
                weight: 1.0,
                min: Some(Px(0.0)),
                max: None,
            },
            Sizing::Fixed(Px(SPLITTER_LINE_PX)),
            Edges::new(Px(SPLITTER_LINE_PX), Px(0.0), Px(0.0), Px(0.0)),
        )
    };
    let entry = StyleEntry::new()
        .with_layout(LayoutStyle::new().with_width(width).with_height(height))
        .with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(Color::TRANSPARENT))
                .with_foreground(ColorVal::INHERIT)
                .with_border_color(ColorVal::INHERIT)
                .with_border_widths(border_widths),
        )
        .with_transition(TransitionSpec::fast());
    intern(setup, entry)
}

fn intern(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    entry: StyleEntry,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(entry)
        .map_err(|_| RegisterError::RegistryFull)
}
