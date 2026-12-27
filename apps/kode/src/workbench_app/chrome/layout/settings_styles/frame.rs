// @author kongweiguang
#![deny(unsafe_code)]

//! The modal's fixed shell keeps navigation, content, and footer independently sized.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, Edges, Px, StyleEntry, StyleId, ValueState};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes, PaintStyle};
use kpui::types::Corners;

use super::super::super::{
    card, column, container, fixed, grow, grow_max, grow_min_zero, intern, no_padding, row, tokens,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

pub(super) struct FrameStyles {
    pub(super) dialog: StyleId,
    pub(super) right_pane: StyleId,
    pub(super) breadcrumb: StyleId,
    pub(super) footer: StyleId,
}

/// Builds a viewport-clamped dialog with a persistent footer and a separate right-pane header.
pub(super) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<FrameStyles, RegisterError> {
    let clip = OverflowAxes::all(Overflow::Clip);
    let font = tokens::font_scale().base();
    let dialog = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                column(
                    grow_max(960.0),
                    grow_max(640.0),
                    no_padding(),
                    AlignItems::Stretch,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.popup))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(font)
                    .with_border_color(ColorVal::literal(colors.popup_border))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(Px(6.0)))
                    .with_elevation(kpui::style::Elevation::Modal),
            ),
    )?;
    let right_pane = container(
        setup,
        column(
            grow_min_zero(),
            grow_min_zero(),
            no_padding(),
            AlignItems::Stretch,
        )
        .with_overflow(clip),
        colors.popup,
        colors.text_body,
        font,
    )?;
    let breadcrumb = card(
        setup,
        row(
            grow(),
            fixed(40.0),
            Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            AlignItems::Center,
        )
        .with_gap(Px(8.0))
        .with_overflow(clip),
        colors.popup,
        colors.text_body,
        font,
        colors.divider,
        Px(0.0),
    )?;
    let footer = card(
        setup,
        row(
            grow(),
            fixed(48.0),
            Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(12.0)),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::SpaceBetween)
        .with_gap(Px(8.0))
        .with_overflow(clip),
        colors.dock,
        colors.text_body,
        font,
        colors.divider,
        Px(0.0),
    )?;
    Ok(FrameStyles {
        dialog,
        right_pane,
        breadcrumb,
        footer,
    })
}
