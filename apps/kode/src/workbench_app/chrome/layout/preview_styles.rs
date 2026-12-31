// @author kongweiguang
#![deny(unsafe_code)]

//! Preview pane single header, pixel-scrolled viewport, H1..H6 scale, neutral inline code
//! capsules, real table grids, Mermaid cards, and docked/floating TOC rail styles.

mod palette;

pub(crate) use self::palette::compute_preview_palette;

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Edges, LayoutStyle, Px, Sizing, StyleId, ValueState};
use kpui::style::{
    AlignItems, Elevation, FontFamily, FontStyle, JustifyContent, TextAlign, TextOverflow,
    WhiteSpace,
};
use kpui::types::{Color, FontWeight};

use super::super::tokens;
use super::super::{column, container, fixed, grow_min_zero, no_padding, row};
use super::spec::{
    bg_only, bordered, bottom_line, clip_all, edges, elevated, inline_span, left_line, pad_lr,
    pad_vh, right_line, table_cell, text_role, top_line,
};
use crate::workbench_app::geometry::PANEL_HEADER_H;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered layout, rich inline, table, Mermaid, and TOC styles for the preview pane.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PreviewStyles {
    pub(crate) surface: StyleId,
    pub(crate) header: StyleId,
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
    pub(crate) horizontal_rule: StyleId,
    pub(crate) link_chip_row: StyleId,
    pub(crate) link_chip: StyleId,
    pub(crate) link_chip_text: StyleId,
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
    pub(crate) inline_strike_line: StyleId,
    pub(crate) inline_strike_wrap: StyleId,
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
    let (sp, fs, rad) = (tokens::spacing(), tokens::font_scale(), tokens::radii());
    let clip = clip_all();
    let pal = compute_preview_palette(colors);
    let fg = colors.text_body;
    let div = colors.divider;
    let b1 = Edges::all(tokens::DIVIDER_PX);
    let bl = bottom_line(tokens::DIVIDER_PX.0);
    let rl = right_line(tokens::DIVIDER_PX.0);
    let ll = left_line(tokens::DIVIDER_PX.0);
    let col_fit = column(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_overflow(clip);
    let row_fit = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Stretch).with_overflow(clip);

    let surface = container(setup, column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, fs.base())?;
    let header = bordered(
        setup,
        row(grow_min_zero(), fixed(PANEL_HEADER_H), pad_lr(sp.s12().0, sp.s12().0), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s8()).with_overflow(clip),
        colors.dock, fg, div, bl, Px(0.0), fs.sm(),
    )?;
    let body_row = container(setup, row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.card, fg, fs.base())?;
    let stream_viewport = container(setup, column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), Color::TRANSPARENT, fg, fs.base())?;
    let stream_content = container(
        setup,
        column(grow_min_zero(), Sizing::FitContent, edges(sp.s12().0, tokens::SCROLLBAR_HIT + 12.0, sp.s16().0, sp.s16().0), AlignItems::Stretch)
            .with_gap(sp.s8()).with_overflow(clip),
        Color::TRANSPARENT, fg, fs.base(),
    )?;
    let (toc_rail, toc_floating, toc_item, toc_item_active, toc_item_text, toc_item_text_active) =
        register_toc_styles(setup, colors, ll)?;

    let cell_l = row(grow_min_zero(), Sizing::FitContent, pad_vh(sp.s4().0, sp.s8().0), AlignItems::Center).with_overflow(clip);
    let wrapped = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, c, s, w| {
        text_role(setup, c, s, w, WhiteSpace::Normal, false)
    };
    let code_capsule = bordered(setup, LayoutStyle::new(), pal.code_pill_bg, Color::TRANSPARENT, pal.code_pill_border, Edges::all(Px(1.0)), Px(0.0), fs.sm())?;

    Ok(PreviewStyles {
        surface, header, body_row, stream_viewport, stream_content,
        toc_rail, toc_floating, toc_item, toc_item_active, toc_item_text, toc_item_text_active,
        heading1_row: bordered(setup, column(grow_min_zero(), Sizing::FitContent, edges(4.0, 0.0, 6.0, 0.0), AlignItems::Stretch).with_overflow(clip), Color::TRANSPARENT, fg, div, bl, Px(0.0), fs.xl())?,
        blockquote_box: bordered(setup, column(grow_min_zero(), Sizing::FitContent, pad_vh(sp.s6().0, sp.s12().0), AlignItems::Stretch).with_overflow(clip), colors.active_line, colors.text_muted, colors.accent, left_line(3.0), Px(0.0), fs.base())?,
        code_card: bordered(setup, column(grow_min_zero(), Sizing::FitContent, edges(sp.s8().0, sp.s12().0, sp.s12().0, sp.s12().0), AlignItems::Stretch).with_gap(sp.s6()).with_overflow(clip), pal.code_card_bg, fg, div, b1, rad.md(), fs.sm())?,
        code_header: container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s8()).with_overflow(clip), Color::TRANSPARENT, colors.text_dim, fs.sm())?,
        code_body: container(setup, col_fit.with_gap(Px(0.0)), Color::TRANSPARENT, fg, Px(tokens::CODE_FONT))?,
        table_card: bordered(setup, col_fit.with_gap(Px(0.0)), colors.card, fg, div, b1, rad.md(), fs.sm())?,
        table_header_row: bordered(setup, row_fit, pal.table_header_bg, fg, div, bl, Px(0.0), fs.sm())?,
        table_row_even: bordered(setup, row_fit, colors.card, fg, div, bl, Px(0.0), fs.sm())?,
        table_row_odd: bordered(setup, row_fit, pal.table_odd_bg, fg, div, bl, Px(0.0), fs.sm())?,
        table_cell_left: table_cell(setup, cell_l, fg, div, rl, TextAlign::Start, fs.sm())?,
        table_cell_center: table_cell(setup, cell_l, fg, div, rl, TextAlign::Center, fs.sm())?,
        table_cell_right: table_cell(setup, cell_l, fg, div, rl, TextAlign::End, fs.sm())?,
        list_row: container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Start).with_gap(sp.s6()).with_overflow(clip), Color::TRANSPARENT, fg, fs.base())?,
        list_marker: container(setup, LayoutStyle::new().with_width(Sizing::FitContent).with_height(Sizing::FitContent), Color::TRANSPARENT, colors.text_dim, fs.base())?,
        mermaid_card: bordered(setup, column(grow_min_zero(), Sizing::FitContent, Edges::all(sp.s8()), AlignItems::Stretch).with_gap(sp.s6()).with_overflow(clip), colors.dock, fg, div, b1, rad.md(), fs.sm())?,
        mermaid_header: container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s8()).with_overflow(clip), Color::TRANSPARENT, colors.accent, fs.sm())?,
        mermaid_node_row: container(setup, row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(sp.s6()).with_overflow(clip), Color::TRANSPARENT, fg, fs.sm())?,
        mermaid_node: bordered(setup, row(Sizing::FitContent, Sizing::FitContent, pad_vh(3.0, sp.s8().0), AlignItems::Center).with_overflow(clip), colors.active_line, fg, colors.accent, b1, rad.sm(), fs.sm())?,
        image_card: bordered(setup, column(grow_min_zero(), Sizing::FitContent, Edges::all(sp.s8()), AlignItems::Center).with_gap(sp.s4()).with_overflow(clip), colors.dock, colors.text_muted, div, b1, rad.md(), fs.sm())?,
        horizontal_rule: bordered(setup, column(grow_min_zero(), fixed(1.0), pad_vh(sp.s6().0, 0.0), AlignItems::Stretch), Color::TRANSPARENT, pal.hr_color, pal.hr_color, top_line(tokens::DIVIDER_PX.0), Px(0.0), fs.sm())?,
        link_chip_row: container(setup, row(grow_min_zero(), Sizing::FitContent, edges(2.0, 0.0, 0.0, 0.0), AlignItems::Center).with_gap(sp.s6()).with_overflow(clip), Color::TRANSPARENT, pal.link_fg, fs.xs())?,
        link_chip: bordered(setup, row(Sizing::FitContent, Sizing::FitContent, pad_vh(1.0, sp.s6().0), AlignItems::Center).with_overflow(clip), pal.link_chip_bg, pal.link_fg, div, b1, rad.sm(), fs.xs())?,
        link_chip_text: inline_span(setup, pal.link_fg, FontFamily::UiSans, FontWeight::NORMAL, FontStyle::Normal, fs.xs())?,
        heading1: wrapped(setup, fg, fs.xl(), FontWeight::BOLD)?,
        heading2: wrapped(setup, fg, Px(19.0), FontWeight::BOLD)?,
        heading3: wrapped(setup, fg, Px(16.0), FontWeight::BOLD)?,
        heading4: wrapped(setup, fg, Px(14.5), FontWeight::BOLD)?,
        heading5: wrapped(setup, colors.text_muted, fs.base(), FontWeight::BOLD)?,
        heading6: wrapped(setup, colors.text_dim, fs.sm(), FontWeight::BOLD)?,
        paragraph: wrapped(setup, fg, fs.base(), FontWeight::NORMAL)?,
        blockquote_text: wrapped(setup, colors.text_muted, fs.base(), FontWeight::NORMAL)?,
        inline_bold: inline_span(setup, fg, FontFamily::UiSans, FontWeight::BOLD, FontStyle::Normal, fs.base())?,
        inline_italic: inline_span(setup, fg, FontFamily::UiSans, FontWeight::NORMAL, FontStyle::Italic, fs.base())?,
        inline_bold_italic: inline_span(setup, fg, FontFamily::UiSans, FontWeight::BOLD, FontStyle::Italic, fs.base())?,
        inline_strike: inline_span(setup, pal.strike_fg, FontFamily::UiSans, FontWeight::NORMAL, FontStyle::Normal, fs.base())?,
        inline_code: inline_span(setup, fg, FontFamily::Mono, FontWeight::NORMAL, FontStyle::Normal, Px(tokens::CODE_FONT - 1.0))?,
        inline_link: inline_span(setup, pal.link_fg, FontFamily::UiSans, FontWeight::NORMAL, FontStyle::Normal, fs.base())?,
        inline_link_bold: inline_span(setup, pal.link_fg, FontFamily::UiSans, FontWeight::BOLD, FontStyle::Normal, fs.base())?,
        inline_code_bg: code_capsule,
        inline_strike_bg: bg_only(setup, pal.strike_bg)?,
        inline_strike_line: bg_only(setup, pal.strike_fg)?,
        inline_strike_wrap: container(setup, col_fit, Color::TRANSPARENT, fg, fs.base())?,
    })
}

fn register_toc_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    ll: Edges<Px>,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let (sp, rad, fs) = (tokens::spacing(), tokens::radii(), tokens::font_scale());
    let clip = clip_all();
    let rail = bordered(
        setup,
        column(fixed(200.0), grow_min_zero(), Edges::all(sp.s8()), AlignItems::Stretch).with_gap(Px(2.0)).with_overflow(clip),
        colors.dock, colors.text_muted, colors.divider, ll, Px(0.0), fs.sm(),
    )?;
    // Force alpha 255 on floating TOC popups so underlying GFM tables never bleed through.
    let floating = elevated(
        setup,
        column(grow_min_zero(), Sizing::FitContent, pad_vh(8.0, sp.s8().0), AlignItems::Stretch).with_gap(Px(2.0)).with_overflow(clip),
        opaque_rgb(colors.popup), colors.text_muted, colors.popup_border, rad.md(), fs.sm(), Elevation::Medium,
    )?;
    let item_l = row(grow_min_zero(), fixed(24.0), pad_lr(sp.s6().0, sp.s6().0), AlignItems::Center)
        .with_overflow(clip).with_text_overflow(TextOverflow::Ellipsis);
    let item = bordered(setup, item_l, Color::TRANSPARENT, colors.text_muted, Color::TRANSPARENT, left_line(2.0), rad.sm(), fs.sm())?;
    let item_active = bordered(setup, item_l, colors.active_line, colors.accent, colors.accent, left_line(2.0), rad.sm(), fs.sm())?;
    let item_text = text_role(setup, colors.text_muted, fs.sm(), FontWeight::NORMAL, WhiteSpace::NoWrap, true)?;
    let item_text_active = text_role(setup, colors.accent, fs.sm(), FontWeight::BOLD, WhiteSpace::NoWrap, true)?;
    Ok((rail, floating, item, item_active, item_text, item_text_active))
}

/// Returns an opaque copy of `color` by inverting premultiplication when `alpha` is in `1..255`.
fn opaque_rgb(color: Color) -> Color {
    let [pr, pg, pb, a] = color.to_rgba8_premul();
    if a == 255 { return color; }
    if a == 0 { return Color::from_rgba8_unpremultiplied(0, 0, 0, 255); }
    let unpremul = |c: u8| -> u8 {
        (((u32::from(c) * 255) + (u32::from(a) / 2)) / u32::from(a)).min(255) as u8
    };
    Color::from_rgba8_unpremultiplied(unpremul(pr), unpremul(pg), unpremul(pb), 255)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_rgb_preserves_straight_channels_for_translucent_and_opaque_popups() {
        let opaque = Color::from_rgba8_unpremultiplied(30, 34, 42, 255);
        assert_eq!(opaque_rgb(opaque), opaque);
        let [r, g, b, a] = opaque_rgb(Color::from_rgba8_unpremultiplied(200, 100, 50, 128)).to_rgba8_premul();
        assert_eq!(a, 255);
        assert!(r.abs_diff(200) <= 1 && g.abs_diff(100) <= 1 && b.abs_diff(50) <= 1);
        assert_eq!(opaque_rgb(Color::TRANSPARENT), Color::BLACK);
    }
}
