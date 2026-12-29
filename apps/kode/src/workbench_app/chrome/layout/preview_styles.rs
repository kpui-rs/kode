// @author kongweiguang
#![deny(unsafe_code)]

//! Preview pane header, summary bar, wrapping Markdown stream, and clipped code-block styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes, WhiteSpace};
use kpui::types::{Color, Corners, FontWeight};

use super::super::tokens::{self, TIGHT_GAP};
use super::super::{column, container, fixed, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::geometry::PANEL_HEADER_H;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered layout and wrapped-text styles shared by the multimodal preview pane.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PreviewStyles {
    pub(crate) surface: StyleId,
    pub(crate) header: StyleId,
    pub(crate) summary_bar: StyleId,
    pub(crate) body_row: StyleId,
    pub(crate) stream: StyleId,
    pub(crate) toc_rail: StyleId,
    pub(crate) blockquote_box: StyleId,
    pub(crate) code_card: StyleId,
    pub(crate) code_header: StyleId,
    pub(crate) code_body: StyleId,
    pub(crate) table_card: StyleId,
    pub(crate) heading1: StyleId,
    pub(crate) heading2: StyleId,
    pub(crate) heading3: StyleId,
    pub(crate) paragraph: StyleId,
    pub(crate) blockquote_text: StyleId,
}

/// Registers preview containers and wrapping text styles in bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<PreviewStyles, RegisterError> {
    let fs = tokens::font_scale();
    let (surface, header, summary_bar, body_row, stream, toc_rail) =
        register_surfaces(setup, colors)?;
    let (blockquote_box, code_card, code_header, code_body, table_card) =
        register_cards(setup, colors)?;
    Ok(PreviewStyles {
        surface,
        header,
        summary_bar,
        body_row,
        stream,
        toc_rail,
        blockquote_box,
        code_card,
        code_header,
        code_body,
        table_card,
        heading1: wrapped_text(setup, colors.text_body, fs.xl(), FontWeight::BOLD)?,
        heading2: wrapped_text(setup, colors.text_body, fs.md(), FontWeight::BOLD)?,
        heading3: wrapped_text(setup, colors.accent, fs.base(), FontWeight::BOLD)?,
        paragraph: wrapped_text(setup, colors.text_body, fs.base(), FontWeight::NORMAL)?,
        blockquote_text: wrapped_text(setup, colors.text_muted, fs.base(), FontWeight::NORMAL)?,
    })
}

/// Registers the outer preview surface, header divider, summary bar, stream, and TOC rail.
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let surface_layout = column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip);
    let surface = container(setup, surface_layout, colors.card, colors.text_body, fs.base())?;
    let header_layout = row(
        grow_min_zero(),
        fixed(PANEL_HEADER_H),
        Edges::new(Px(0.0), sp.s12(), Px(0.0), sp.s12()),
        AlignItems::Center,
    )
    .with_justify_content(JustifyContent::SpaceBetween)
    .with_gap(sp.s8())
    .with_overflow(clip);
    let bottom_line = Edges::new(Px(0.0), Px(0.0), tokens::DIVIDER_PX, Px(0.0));
    let header = bordered_box(setup, header_layout, colors.dock, colors.text_body, colors.divider, bottom_line, Corners::all(Px(0.0)), fs.sm())?;
    let summary_layout = row(
        grow_min_zero(),
        Sizing::FitContent,
        Edges::new(sp.s6(), sp.s16(), sp.s6(), sp.s16()),
        AlignItems::Center,
    )
    .with_overflow(clip);
    let summary_bar = bordered_box(setup, summary_layout, colors.card, colors.text_dim, colors.divider, bottom_line, Corners::all(Px(0.0)), fs.sm())?;
    let body_layout = row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip);
    let body_row = container(setup, body_layout, colors.card, colors.text_body, fs.base())?;
    let stream_layout = column(
        grow_min_zero(),
        grow_min_zero(),
        Edges::new(sp.s12(), sp.s16(), sp.s16(), sp.s16()),
        AlignItems::Stretch,
    )
    .with_gap(sp.s8())
    .with_overflow(clip);
    let stream = container(setup, stream_layout, Color::TRANSPARENT, colors.text_body, fs.base())?;
    let toc_layout = column(fixed(200.0), grow_min_zero(), Edges::all(sp.s12()), AlignItems::Stretch)
        .with_gap(sp.s4())
        .with_overflow(clip);
    let left_line = Edges::new(Px(0.0), Px(0.0), Px(0.0), tokens::DIVIDER_PX);
    let toc_rail = bordered_box(setup, toc_layout, colors.dock, colors.text_muted, colors.divider, left_line, Corners::all(Px(0.0)), fs.sm())?;
    Ok((surface, header, summary_bar, body_row, stream, toc_rail))
}

/// Registers clipped blockquote, fenced code-block, and Markdown table card styles.
fn register_cards(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let rad = tokens::radii();
    let clip = OverflowAxes::all(Overflow::Clip);
    let bq_layout = column(
        grow_min_zero(),
        Sizing::FitContent,
        Edges::new(sp.s4(), sp.s8(), sp.s4(), sp.s12()),
        AlignItems::Stretch,
    )
    .with_overflow(clip);
    let bq_border = Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(2.0));
    let blockquote_box = bordered_box(setup, bq_layout, colors.active_line, colors.text_muted, colors.accent, bq_border, Corners::all(Px(0.0)), fs.base())?;
    let code_card_layout = column(
        grow_min_zero(),
        Sizing::FitContent,
        Edges::new(sp.s8(), sp.s12(), sp.s12(), sp.s12()),
        AlignItems::Stretch,
    )
    .with_gap(sp.s6())
    .with_overflow(clip);
    let all_border = Edges::all(tokens::DIVIDER_PX);
    let code_card = bordered_box(setup, code_card_layout, colors.dock, colors.text_body, colors.divider, all_border, Corners::all(rad.md()), fs.sm())?;
    let code_header_layout = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center)
        .with_justify_content(JustifyContent::SpaceBetween)
        .with_gap(sp.s8())
        .with_overflow(clip);
    let code_header = container(setup, code_header_layout, Color::TRANSPARENT, colors.text_dim, fs.sm())?;
    let code_body_layout = column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch)
        .with_gap(Px(0.0))
        .with_overflow(clip);
    let code_body = container(setup, code_body_layout, Color::TRANSPARENT, colors.text_body, Px(tokens::CODE_FONT))?;
    let table_layout = column(grow_min_zero(), Sizing::FitContent, Edges::all(sp.s8()), AlignItems::Stretch)
        .with_gap(TIGHT_GAP)
        .with_overflow(clip);
    let table_card = bordered_box(setup, table_layout, colors.dock, colors.text_body, colors.divider, all_border, Corners::all(rad.md()), fs.sm())?;
    Ok((blockquote_box, code_card, code_header, code_body, table_card))
}

/// Registers a bordered container style with explicit divider widths and corner radii.
#[allow(
    clippy::too_many_arguments,
    reason = "Flat style helper keeping border, radius, and typography explicit at call sites"
)]
fn bordered_box(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    background: Color,
    foreground: Color,
    border_color: Color,
    border_widths: Edges<Px>,
    corner_radii: Corners<Px>,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_foreground(ColorVal::literal(foreground))
                .with_border_color(ColorVal::literal(border_color))
                .with_border_widths(border_widths)
                .with_corner_radii(corner_radii)
                .with_font_size(font_size),
        ),
    )
}

/// Registers a wrapping UI text style (`WhiteSpace::Normal`) that fills column cross-width.
fn wrapped_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
    weight: FontWeight,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::FitContent)
                    .with_height(Sizing::FitContent),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(foreground))
                    .with_font_size(font_size)
                    .with_font_weight(weight)
                    .with_white_space(WhiteSpace::Normal),
            ),
    )
}
