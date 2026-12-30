// @author kongweiguang
#![deny(unsafe_code)]

//! Scrollable Settings body viewport plus the slim proportional overlay scrollbar.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, Edges, Sizing, StyleEntry, StyleId, ValueState};
use kpui::style::{AlignItems, Overflow, OverflowAxes, PaintStyle};
use kpui::types::{Color, Corners};

use super::super::super::tokens::{self, PANEL_INSET};
use super::super::super::{column, container, fixed, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Slim Settings overlay scrollbar width shared with emission.
pub(super) const SCROLLBAR_TRACK_W_PX: f32 = 6.0;

    pub(super) struct ScrollStyles {
    pub(super) content: StyleId,
    pub(super) track: StyleId,
    pub(super) thumb: StyleId,
    pub(super) sidebar_tree_viewport: StyleId,
    pub(super) scroll_row: StyleId,
}

/// Registers the padded scroll content, clipped tree viewport, and 6px proportional scrollbar.
pub(super) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ScrollStyles, RegisterError> {
    let sp = tokens::spacing();
    let grow_y = Sizing::Grow {
        weight: 1.0,
        min: Some(kpui::prelude::Px(0.0)),
        max: None,
    };
    let sm = tokens::font_scale().sm();
    // Use `grow_min_zero()` instead of `Percent(1.0)` so the sibling 6px scrollbar track
    // stays inside `scroll_row` instead of being pushed past `right_pane` and clipped.
    let content = container(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            Edges::new(sp.s12(), sp.s16(), sp.s12(), sp.s16()),
            AlignItems::Stretch,
        )
        .with_gap(PANEL_INSET)
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        Color::TRANSPARENT,
        colors.text_body,
        sm,
    )?;
    let viewport = |gap: f32| {
        row(Sizing::Percent(1.0), grow_y, no_padding(), AlignItems::Stretch)
            .with_gap(kpui::prelude::Px(gap))
            .with_overflow(OverflowAxes::all(Overflow::Clip))
    };
    let sidebar_tree_viewport = container(setup, viewport(2.0), Color::TRANSPARENT, colors.text_body, sm)?;
    let scroll_row = container(setup, viewport(0.0), Color::TRANSPARENT, colors.text_body, sm)?;
    let (track, thumb) = register_scrollbar_parts(setup, colors)?;
    Ok(ScrollStyles {
        content,
        track,
        thumb,
        sidebar_tree_viewport,
        scroll_row,
    })
}

fn register_scrollbar_parts(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let track = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(fixed(SCROLLBAR_TRACK_W_PX), Sizing::Percent(1.0), no_padding(), AlignItems::Stretch)
                    .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))),
    )?;
    let thumb = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(fixed(SCROLLBAR_TRACK_W_PX), fixed(1.0), no_padding(), AlignItems::Stretch)
                    .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(kpui::kit::with_alpha(
                        colors.text_muted,
                        150.0 / 255.0,
                    )))
                    .with_corner_radii(Corners::all(tokens::radii().pill())),
            ),
    )?;
    Ok((track, thumb))
}
