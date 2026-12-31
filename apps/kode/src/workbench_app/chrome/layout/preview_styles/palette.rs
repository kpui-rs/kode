// @author kongweiguang
#![deny(unsafe_code)]

//! Single-source WCAG AA contrast palette derivation for Markdown preview surfaces and text.

use kpui::kit::{contrast_ratio, with_alpha};
use kpui::types::Color;

use crate::workbench_app::theme::ThemeColors;

/// WCAG-audited colors derived for Markdown preview elements across Dark and Light themes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PreviewPalette {
    pub(crate) code_pill_bg: Color,
    pub(crate) code_pill_border: Color,
    pub(crate) strike_fg: Color,
    pub(crate) strike_bg: Color,
    pub(crate) code_card_bg: Color,
    pub(crate) table_header_bg: Color,
    pub(crate) table_odd_bg: Color,
    pub(crate) link_fg: Color,
    pub(crate) link_chip_bg: Color,
    pub(crate) hr_color: Color,
}

/// Computes contrast-safe Markdown preview colors for any built-in Dark or Light theme.
pub(crate) fn compute_preview_palette(colors: ThemeColors) -> PreviewPalette {
    let code_pill_bg = with_alpha(colors.text_body, 0.09);
    let code_pill_border = with_alpha(colors.text_body, 0.14);
    let strike_bg = with_alpha(colors.text_dim, 0.12);
    let strike_comp = composite_over_opaque(strike_bg, colors.card);
    let strike_fg = ensure_min_contrast(colors.text_dim, strike_comp, 4.6);

    let table_header_bg = with_alpha(colors.accent, 0.10);
    let table_odd_bg = with_alpha(colors.dock, 0.55);
    let link_chip_bg = with_alpha(colors.accent, 0.08);
    let header_comp = composite_over_opaque(table_header_bg, colors.card);
    let chip_comp = composite_over_opaque(link_chip_bg, colors.card);
    let odd_comp = composite_over_opaque(table_odd_bg, colors.card);
    let link_fg = [colors.card, colors.active_line, header_comp, chip_comp, odd_comp]
        .into_iter()
        .fold(colors.accent, |fg, bg| ensure_min_contrast(fg, bg, 4.6));

    // Slightly deepen fenced code surface on dark themes only when comment ink dips below AA.
    let code_card_bg = if contrast_ratio(colors.syn_comment, colors.dock) >= 4.55 {
        colors.dock
    } else if contrast_ratio(colors.syn_comment, colors.card) >= 4.55 {
        colors.card
    } else {
        shift_luma(colors.dock, !is_light(colors.card), 0.08)
    };
    let hr_color = if contrast_ratio(colors.divider, colors.card) >= 1.3 {
        colors.divider
    } else {
        composite_over_opaque(with_alpha(colors.text_dim, 0.35), colors.card)
    };
    PreviewPalette {
        code_pill_bg,
        code_pill_border,
        strike_fg,
        strike_bg,
        code_card_bg,
        table_header_bg,
        table_odd_bg,
        link_fg,
        link_chip_bg,
        hr_color,
    }
}

fn is_light(color: Color) -> bool {
    let [r, g, b, _] = color.to_rgba8_premul();
    (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) > 128_000
}

fn composite_over_opaque(fg: Color, bg: Color) -> Color {
    let [fr, fg_c, fb, fa] = fg.to_rgba8_premul();
    let [br, bg_c, bb, _] = bg.to_rgba8_premul();
    let inv = 255_u32.saturating_sub(u32::from(fa));
    let mix = |f: u8, b: u8| -> u8 {
        (u32::from(f) + (u32::from(b) * inv + 127) / 255).min(255) as u8
    };
    Color::from_rgba8_unpremultiplied(mix(fr, br), mix(fg_c, bg_c), mix(fb, bb), 255)
}

fn shift_luma(color: Color, lighten: bool, step: f32) -> Color {
    let [r, g, b, _] = color.to_rgba8_premul();
    let adj = |c: u8| -> u8 {
        let v = f32::from(c) / 255.0;
        let next = if lighten { v + (1.0 - v) * step } else { v * (1.0 - step) };
        (next * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Color::from_rgba8_unpremultiplied(adj(r), adj(g), adj(b), 255)
}

fn ensure_min_contrast(fg: Color, bg: Color, min_ratio: f32) -> Color {
    if contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let lighten = !is_light(bg);
    let mut cur = fg;
    for _ in 0..24 {
        cur = shift_luma(cur, lighten, 0.08);
        if contrast_ratio(cur, bg) >= min_ratio {
            return cur;
        }
    }
    cur
}
