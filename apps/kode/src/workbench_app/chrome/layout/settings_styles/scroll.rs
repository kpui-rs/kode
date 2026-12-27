// @author kongweiguang
#![deny(unsafe_code)]

//! Scrollable Settings body viewport plus the slim proportional overlay scrollbar.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, Edges, Sizing, StyleEntry, StyleId, ValueState};
use kpui::style::{AlignItems, Overflow, OverflowAxes, PaintStyle};
use kpui::types::{Color, Corners};

use super::super::super::tokens::{self, PANEL_INSET};
use super::super::super::{column, container, fixed, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Slim Settings overlay scrollbar width shared with emission.
pub(super) const SCROLLBAR_TRACK_W_PX: f32 = 6.0;

pub(super) struct ScrollStyles {
    pub(super) content: StyleId,
    pub(super) track: StyleId,
    pub(super) thumb: StyleId,
}

/// Registers the padded scroll content, transparent track, and 6px proportional thumb.
pub(super) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<ScrollStyles, RegisterError> {
    let sp = tokens::spacing();
    let content = container(
        setup,
        column(
            Sizing::Percent(1.0),
            Sizing::FitContent,
            Edges::new(sp.s12(), sp.s16(), sp.s12(), sp.s16()),
            AlignItems::Stretch,
        )
        .with_gap(PANEL_INSET)
        .with_overflow(OverflowAxes::all(Overflow::Visible)),
        Color::TRANSPARENT,
        colors.text_body,
        tokens::font_scale().sm(),
    )?;
    let track = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    fixed(SCROLLBAR_TRACK_W_PX),
                    fixed(1.0),
                    no_padding(),
                    AlignItems::Stretch,
                )
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT))),
    )?;
    let thumb = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(SCROLLBAR_TRACK_W_PX),
                    fixed(1.0),
                    no_padding(),
                    AlignItems::Stretch,
                )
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
    Ok(ScrollStyles {
        content,
        track,
        thumb,
    })
}
