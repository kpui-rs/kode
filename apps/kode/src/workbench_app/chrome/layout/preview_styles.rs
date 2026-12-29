// @author kongweiguang
#![deny(unsafe_code)]

//! Preview pane single header, pixel-scrolled viewport, H1..H6 scale, neutral inline code
//! capsules, real table grids, Mermaid cards, and docked/floating TOC rail styles.

use kpui::kernel::RegisterError;
use kpui::kit::with_alpha;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintOverride, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{
    AlignItems, FontFamily, FontStyle, JustifyContent, Overflow, OverflowAxes, TextAlign,
    WhiteSpace,
};
use kpui::types::{Color, Corners, FontWeight, StateMask};

use super::super::tokens;
use super::super::{column, container, fixed, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::geometry::PANEL_HEADER_H;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered layout, rich inline, table, Mermaid, and TOC styles for the preview pane.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PreviewStyles {
    pub(crate) surface: StyleId,
    pub(crate) header: StyleId,
    pub(crate) header_actions: StyleId,
    pub(crate) header_chip: StyleId,
    pub(crate) header_chip_active: StyleId,
    pub(crate) body_row: StyleId,
    pub(crate) stream_viewport: StyleId,
    pub(crate) stream_content: StyleId,
    pub(crate) toc_rail: StyleId,
    pub(crate) toc_floating: StyleId,
    pub(crate) toc_item: StyleId,
    pub(crate) toc_item_active: StyleId,
    pub(crate) toc_item_text: StyleId,
    pub(crate) toc_item_text_active: StyleId,
    pub(crate) heading1_row: StyleId,
    pub(crate) blockquote_box: StyleId,
    pub(crate) code_card: StyleId,
    pub(crate) code_header: StyleId,
    pub(crate) code_body: StyleId,
    pub(crate) table_card: StyleId,
    pub(crate) table_header_row: StyleId,
    pub(crate) table_row_even: StyleId,
    pub(crate) table_row_odd: StyleId,
    pub(crate) table_cell_left: StyleId,
    pub(crate) table_cell_center: StyleId,
    pub(crate) table_cell_right: StyleId,
    pub(crate) list_row: StyleId,
    pub(crate) list_marker: StyleId,
    pub(crate) mermaid_card: StyleId,
    pub(crate) mermaid_header: StyleId,
    pub(crate) mermaid_node_row: StyleId,
    pub(crate) mermaid_node: StyleId,
    pub(crate) image_card: StyleId,
    pub(crate) heading1: StyleId,
    pub(crate) heading2: StyleId,
    pub(crate) heading3: StyleId,
    pub(crate) heading4: StyleId,
    pub(crate) heading5: StyleId,
    pub(crate) heading6: StyleId,
    pub(crate) paragraph: StyleId,
    pub(crate) blockquote_text: StyleId,
    pub(crate) inline_bold: StyleId,
    pub(crate) inline_italic: StyleId,
    pub(crate) inline_bold_italic: StyleId,
    pub(crate) inline_strike: StyleId,
    pub(crate) inline_code: StyleId,
    pub(crate) inline_link: StyleId,
    pub(crate) inline_link_bold: StyleId,
    pub(crate) inline_code_bg: StyleId,
    pub(crate) inline_strike_bg: StyleId,
}

impl PreviewStyles {
    /// Returns the distinct heading style for level `2..=6` (H1 routes through `heading1`).
    pub(crate) const fn heading(&self, level: u8) -> StyleId {
        match level {
            0 | 1 => self.heading1,
            2 => self.heading2,
            3 => self.heading3,
            4 => self.heading4,
            5 => self.heading5,
            _ => self.heading6,
        }
    }
}

/// Registers preview containers, H1..H6 hierarchy, neutral inline code capsules, and TOC styles.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<PreviewStyles, RegisterError> {
    let fs = tokens::font_scale();
    let (surface, header, header_actions, body_row, stream_viewport, stream_content) =
        register_surfaces(setup, colors)?;
    let (header_chip, header_chip_active) = register_header_chips(setup, colors)?;
    let (heading1_row, blockquote_box, code_card, code_header, code_body, table_card) =
        register_cards(setup, colors)?;
    let (table_header_row, table_row_even, table_row_odd, table_cell_left, table_cell_center, table_cell_right) =
        register_table_styles(setup, colors)?;
    let cards = register_rich_cards(setup, colors)?;
    let (toc_rail, toc_floating, toc_item, toc_item_active, toc_item_text, toc_item_text_active) =
        register_toc_styles(setup, colors)?;
    // Neutral subtle pill tint matching Winc/GitHub so inline code never resembles blue links.
    let code_pill_bg = with_alpha(colors.text_body, 0.09);
    let code_pill_border = with_alpha(colors.text_body, 0.14);
    let strike_bg = with_alpha(colors.text_dim, 0.12);
    Ok(PreviewStyles {
        surface,
        header,
        header_actions,
        header_chip,
        header_chip_active,
        body_row,
        stream_viewport,
        stream_content,
        toc_rail,
        toc_floating,
        toc_item,
        toc_item_active,
        toc_item_text,
        toc_item_text_active,
        heading1_row,
        blockquote_box,
        code_card,
        code_header,
        code_body,
        table_card,
        table_header_row,
        table_row_even,
        table_row_odd,
        table_cell_left,
        table_cell_center,
        table_cell_right,
        list_row: cards.list_row,
        list_marker: cards.list_marker,
        mermaid_card: cards.mermaid_card,
        mermaid_header: cards.mermaid_header,
        mermaid_node_row: cards.mermaid_node_row,
        mermaid_node: cards.mermaid_node,
        image_card: cards.image_card,
        heading1: wrapped_text(setup, colors.text_body, fs.xl(), FontWeight::BOLD)?,
        heading2: wrapped_text(setup, colors.text_body, Px(19.0), FontWeight::BOLD)?,
        heading3: wrapped_text(setup, colors.text_body, Px(16.0), FontWeight::BOLD)?,
        heading4: wrapped_text(setup, colors.text_body, Px(14.5), FontWeight::BOLD)?,
        heading5: wrapped_text(setup, colors.text_muted, fs.base(), FontWeight::BOLD)?,
        heading6: wrapped_text(setup, colors.text_dim, fs.sm(), FontWeight::BOLD)?,
        paragraph: wrapped_text(setup, colors.text_body, fs.base(), FontWeight::NORMAL)?,
        blockquote_text: wrapped_text(setup, colors.text_muted, fs.base(), FontWeight::NORMAL)?,
        inline_bold: inline_span_style(setup, colors.text_body, FontFamily::UiSans, FontWeight::BOLD, FontStyle::Normal, fs.base())?,
        inline_italic: inline_span_style(setup, colors.text_body, FontFamily::UiSans, FontWeight::NORMAL, FontStyle::Italic, fs.base())?,
        inline_bold_italic: inline_span_style(setup, colors.text_body, FontFamily::UiSans, FontWeight::BOLD, FontStyle::Italic, fs.base())?,
        inline_strike: inline_span_style(setup, colors.text_dim, FontFamily::UiSans, FontWeight::NORMAL, FontStyle::Normal, fs.base())?,
        inline_code: inline_span_style(setup, colors.text_body, FontFamily::Mono, FontWeight::NORMAL, FontStyle::Normal, Px(tokens::CODE_FONT - 1.0))?,
        inline_link: inline_span_style(setup, colors.accent, FontFamily::UiSans, FontWeight::NORMAL, FontStyle::Normal, fs.base())?,
        inline_link_bold: inline_span_style(setup, colors.accent, FontFamily::UiSans, FontWeight::BOLD, FontStyle::Normal, fs.base())?,
        inline_code_bg: code_capsule_style(setup, code_pill_bg, code_pill_border)?,
        inline_strike_bg: bg_highlight_style(setup, strike_bg)?,
    })
}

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
    let actions_layout = row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center)
        .with_gap(sp.s6());
    let header_actions = container(setup, actions_layout, Color::TRANSPARENT, colors.text_body, fs.sm())?;
    let body_layout = row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip);
    let body_row = container(setup, body_layout, colors.card, colors.text_body, fs.base())?;
    let viewport_layout = column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip);
    let stream_viewport = container(setup, viewport_layout, Color::TRANSPARENT, colors.text_body, fs.base())?;
    // Reserve explicit right gutter for the overlay scrollbar so borders never touch the thumb.
    let right_gutter = Px(tokens::SCROLLBAR_HIT + 12.0);
    let content_layout = column(
        grow_min_zero(),
        Sizing::FitContent,
        Edges::new(sp.s12(), right_gutter, sp.s16(), sp.s16()),
        AlignItems::Stretch,
    )
    .with_gap(sp.s8())
    .with_overflow(clip);
    let stream_content = container(setup, content_layout, Color::TRANSPARENT, colors.text_body, fs.base())?;
    Ok((surface, header, header_actions, body_row, stream_viewport, stream_content))
}

fn register_header_chips(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let chip_layout = row(
        Sizing::FitContent,
        fixed(22.0),
        Edges::new(Px(0.0), tokens::CONTROL_GAP, Px(0.0), tokens::CONTROL_GAP),
        AlignItems::Center,
    );
    let build = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, active: bool| {
        let (bg, fg, border) = if active {
            (colors.accent_soft, colors.accent, colors.accent)
        } else {
            (Color::TRANSPARENT, colors.text_muted, colors.divider)
        };
        intern(
            setup,
            StyleEntry::new()
                .with_layout(chip_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(bg))
                        .with_foreground(ColorVal::literal(fg))
                        .with_border_color(ColorVal::literal(border))
                        .with_border_widths(Edges::all(tokens::DIVIDER_PX))
                        .with_corner_radii(Corners::all(rad.sm()))
                        .with_font_size(fs.xs()),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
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
                                }))
                                .with_border_color(ColorVal::literal(if active {
                                    colors.accent
                                } else {
                                    colors.border_hover
                                })),
                        ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )
    };
    Ok((build(setup, false)?, build(setup, true)?))
}

fn register_toc_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let docked_layout = column(fixed(200.0), grow_min_zero(), Edges::all(sp.s8()), AlignItems::Stretch)
        .with_gap(Px(2.0))
        .with_overflow(clip);
    let left_line = Edges::new(Px(0.0), Px(0.0), Px(0.0), tokens::DIVIDER_PX);
    let toc_rail = bordered_box(setup, docked_layout, colors.dock, colors.text_muted, colors.divider, left_line, Corners::all(Px(0.0)), fs.sm())?;
    let float_layout = column(grow_min_zero(), Sizing::FitContent, Edges::all(sp.s8()), AlignItems::Stretch)
        .with_gap(Px(2.0))
        .with_overflow(clip);
    let toc_floating = bordered_box(setup, float_layout, colors.popup, colors.text_muted, colors.popup_border, Edges::all(tokens::DIVIDER_PX), Corners::all(rad.md()), fs.sm())?;
    let item_layout = row(grow_min_zero(), Sizing::FitContent, Edges::new(Px(3.0), sp.s6(), Px(3.0), sp.s6()), AlignItems::Center)
        .with_overflow(clip);
    let active_border = Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(2.0));
    let toc_item = bordered_box(setup, item_layout, Color::TRANSPARENT, colors.text_muted, Color::TRANSPARENT, active_border, Corners::all(rad.sm()), fs.sm())?;
    let toc_item_active = bordered_box(setup, item_layout, colors.active_line, colors.accent, colors.accent, active_border, Corners::all(rad.sm()), fs.sm())?;
    let toc_item_text = wrapped_text(setup, colors.text_muted, fs.sm(), FontWeight::NORMAL)?;
    let toc_item_text_active = wrapped_text(setup, colors.accent, fs.sm(), FontWeight::BOLD)?;
    Ok((toc_rail, toc_floating, toc_item, toc_item_active, toc_item_text, toc_item_text_active))
}

fn register_cards(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let rad = tokens::radii();
    let clip = OverflowAxes::all(Overflow::Clip);
    let all_border = Edges::all(tokens::DIVIDER_PX);
    let h1_layout = column(grow_min_zero(), Sizing::FitContent, Edges::new(Px(2.0), Px(0.0), Px(2.0), tokens::PANEL_INSET), AlignItems::Stretch).with_overflow(clip);
    let h1_border = Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(3.0));
    let heading1_row = bordered_box(setup, h1_layout, Color::TRANSPARENT, colors.text_body, colors.accent, h1_border, Corners::all(Px(0.0)), fs.xl())?;
    let bq_layout = column(grow_min_zero(), Sizing::FitContent, Edges::new(sp.s6(), sp.s12(), sp.s6(), sp.s12()), AlignItems::Stretch).with_overflow(clip);
    let bq_border = Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(3.0));
    let blockquote_box = bordered_box(setup, bq_layout, colors.active_line, colors.text_muted, colors.accent, bq_border, Corners::all(Px(0.0)), fs.base())?;
    let code_card_layout = column(grow_min_zero(), Sizing::FitContent, Edges::new(sp.s8(), sp.s12(), sp.s12(), sp.s12()), AlignItems::Stretch).with_gap(sp.s6()).with_overflow(clip);
    let code_card = bordered_box(setup, code_card_layout, colors.dock, colors.text_body, colors.divider, all_border, Corners::all(rad.md()), fs.sm())?;
    let code_header_layout = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s8()).with_overflow(clip);
    let code_header = container(setup, code_header_layout, Color::TRANSPARENT, colors.text_dim, fs.sm())?;
    let code_body_layout = column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_gap(Px(0.0)).with_overflow(clip);
    let code_body = container(setup, code_body_layout, Color::TRANSPARENT, colors.text_body, Px(tokens::CODE_FONT))?;
    let table_layout = column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_gap(Px(0.0)).with_overflow(clip);
    let table_card = bordered_box(setup, table_layout, colors.card, colors.text_body, colors.divider, all_border, Corners::all(rad.md()), fs.sm())?;
    Ok((heading1_row, blockquote_box, code_card, code_header, code_body, table_card))
}

fn register_table_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let bottom_line = Edges::new(Px(0.0), Px(0.0), tokens::DIVIDER_PX, Px(0.0));
    let row_layout = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_overflow(clip);
    let header_bg = with_alpha(colors.accent, 0.10);
    let odd_bg = with_alpha(colors.dock, 0.55);
    let table_header_row = bordered_box(setup, row_layout, header_bg, colors.text_body, colors.divider, bottom_line, Corners::all(Px(0.0)), fs.sm())?;
    let table_row_even = bordered_box(setup, row_layout, colors.card, colors.text_body, colors.divider, bottom_line, Corners::all(Px(0.0)), fs.sm())?;
    let table_row_odd = bordered_box(setup, row_layout, odd_bg, colors.text_body, colors.divider, bottom_line, Corners::all(Px(0.0)), fs.sm())?;
    let cell_pad = Edges::new(sp.s4(), sp.s8(), sp.s4(), sp.s8());
    let right_line = Edges::new(Px(0.0), tokens::DIVIDER_PX, Px(0.0), Px(0.0));
    let cell_layout = row(grow_min_zero(), Sizing::FitContent, cell_pad, AlignItems::Center).with_overflow(clip);
    let table_cell_left = table_cell_style(setup, cell_layout, colors, right_line, TextAlign::Start, fs.sm())?;
    let table_cell_center = table_cell_style(setup, cell_layout, colors, right_line, TextAlign::Center, fs.sm())?;
    let table_cell_right = table_cell_style(setup, cell_layout, colors, right_line, TextAlign::End, fs.sm())?;
    Ok((table_header_row, table_row_even, table_row_odd, table_cell_left, table_cell_center, table_cell_right))
}

struct RichCardStyles {
    mermaid_card: StyleId,
    mermaid_header: StyleId,
    mermaid_node_row: StyleId,
    mermaid_node: StyleId,
    image_card: StyleId,
    list_row: StyleId,
    list_marker: StyleId,
}

fn register_rich_cards(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<RichCardStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let rad = tokens::radii();
    let clip = OverflowAxes::all(Overflow::Clip);
    let all_border = Edges::all(tokens::DIVIDER_PX);
    let mermaid_layout = column(grow_min_zero(), Sizing::FitContent, Edges::all(sp.s8()), AlignItems::Stretch).with_gap(sp.s6()).with_overflow(clip);
    let mermaid_card = bordered_box(setup, mermaid_layout, colors.dock, colors.text_body, colors.divider, all_border, Corners::all(rad.md()), fs.sm())?;
    let m_header = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s8()).with_overflow(clip);
    let mermaid_header = container(setup, m_header, Color::TRANSPARENT, colors.accent, fs.sm())?;
    let m_nodes = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(sp.s6()).with_overflow(clip);
    let mermaid_node_row = container(setup, m_nodes, Color::TRANSPARENT, colors.text_body, fs.sm())?;
    let node_chip = row(Sizing::FitContent, Sizing::FitContent, Edges::new(Px(3.0), sp.s8(), Px(3.0), sp.s8()), AlignItems::Center).with_overflow(clip);
    let mermaid_node = bordered_box(setup, node_chip, colors.active_line, colors.text_body, colors.accent, all_border, Corners::all(rad.sm()), fs.sm())?;
    let image_layout = column(grow_min_zero(), Sizing::FitContent, Edges::all(sp.s8()), AlignItems::Center).with_gap(sp.s4()).with_overflow(clip);
    let image_card = bordered_box(setup, image_layout, colors.dock, colors.text_muted, colors.divider, all_border, Corners::all(rad.md()), fs.sm())?;
    let list_layout = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Start).with_gap(sp.s6()).with_overflow(clip);
    let list_row = container(setup, list_layout, Color::TRANSPARENT, colors.text_body, fs.base())?;
    let marker_layout = LayoutStyle::new().with_width(Sizing::FitContent).with_height(Sizing::FitContent);
    let list_marker = container(setup, marker_layout, Color::TRANSPARENT, colors.text_dim, fs.base())?;
    Ok(RichCardStyles { mermaid_card, mermaid_header, mermaid_node_row, mermaid_node, image_card, list_row, list_marker })
}

fn table_cell_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    colors: ThemeColors,
    border_widths: Edges<Px>,
    align: TextAlign,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(Color::TRANSPARENT))
                .with_foreground(ColorVal::literal(colors.text_body))
                .with_border_color(ColorVal::literal(colors.divider))
                .with_border_widths(border_widths)
                .with_font_size(font_size)
                .with_text_align(align)
                .with_white_space(WhiteSpace::Normal),
        ),
    )
}

#[allow(clippy::too_many_arguments, reason = "Flat style helper keeping border, radius, and typography explicit")]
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
                    .with_width(grow_min_zero())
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

fn inline_span_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    family: FontFamily,
    weight: FontWeight,
    style: FontStyle,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(foreground))
                .with_font_family(family)
                .with_font_weight(weight)
                .with_font_style(style)
                .with_font_size(font_size),
        ),
    )
}

fn code_capsule_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    border: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_border_color(ColorVal::literal(border))
                .with_border_widths(Edges::all(Px(1.0))),
        ),
    )
}

fn bg_highlight_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(PaintStyle::new().with_background(ColorVal::literal(background))),
    )
}
