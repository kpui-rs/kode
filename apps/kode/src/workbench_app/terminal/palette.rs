// @author kongweiguang
#![deny(unsafe_code)]

//! Fixed 49-style ANSI color palette and deterministic color quantization.
//!
//! Registers exactly 33 foreground styles (default + 16 ANSI + 16 quantized chromatic anchors)
//! and 16 background highlight styles per appearance, avoiding dynamic `StyleId` allocation and
//! `256 x 256` pair explosions.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, PaintStyle, Px, StyleEntry, StyleId, ValueState};
pub(crate) use super::truecolor::{DEFAULT_MIN_CONTRAST_RATIO, enforce_min_contrast};
use crate::theme::terminal_palette::{
    CANONICAL_ANSI_RGB, EXTRA_FG_ANCHORS_RGB, TERMINAL_ANSI_BG_SLOTS, TERMINAL_ANSI_FG_SLOTS,
    terminal_bg_colors, terminal_fg_colors,
};
pub(crate) use crate::theme::terminal_palette::DEFAULT_TERM_FG_RGBA as DEFAULT_FG_RGBA;
use crate::workbench_app::chrome;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::UiTheme;

/// Number of static foreground `StyleId` slots: default (0) + 16 ANSI + 16 quantized anchors.
pub(crate) const ANSI_FG_SLOTS: usize = TERMINAL_ANSI_FG_SLOTS;

/// Number of static background `StyleId` slots covering the 16 ANSI background tones.
pub(crate) const ANSI_BG_SLOTS: usize = TERMINAL_ANSI_BG_SLOTS;

/// Sentinel `bg_idx` indicating the terminal cell uses the default transparent background.
pub(crate) const BG_DEFAULT: u8 = 0xFF;

/// Minimum WCAG 2.1 contrast ratio enforced for active terminal find match text.
pub(crate) const MIN_FIND_ACTIVE_CONTRAST_RATIO: f32 = 4.5; // TOKEN-ALLOW: WCAG 2.1 AA text contrast ratio

/// Theme-derived styles for terminal search match bands and high-contrast active match ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalFindStyles {
    pub(crate) passive_bg: StyleId,
    pub(crate) active_bg: StyleId,
    pub(crate) active_fg: StyleId,
}

/// Fixed 49-style ANSI palette for one appearance (33 foreground + 16 background `StyleId`s),
/// plus optional high-contrast search-match highlight tokens derived from the active theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AnsiPalette {
    pub(crate) fg: [StyleId; ANSI_FG_SLOTS],
    pub(crate) bg: [StyleId; ANSI_BG_SLOTS],
    pub(crate) find_styles: Option<TerminalFindStyles>,
}

impl AnsiPalette {
    /// Resolves a quantized foreground index (`0..=32`) to its static `StyleId`.
    #[inline]
    pub(crate) const fn style_for_fg(&self, idx: u8) -> StyleId {
        let clamped = if (idx as usize) < ANSI_FG_SLOTS {
            idx as usize
        } else {
            0
        };
        self.fg[clamped]
    }

    /// Resolves a quantized background index (`0..=15`) or returns `None` for `BG_DEFAULT`.
    #[inline]
    pub(crate) const fn style_for_bg(&self, idx: u8) -> Option<StyleId> {
        if idx == BG_DEFAULT || (idx as usize) >= ANSI_BG_SLOTS {
            None
        } else {
            Some(self.bg[idx as usize])
        }
    }

    /// Returns the background highlight style used for mouse drag selection overlays.
    #[inline]
    pub(crate) const fn selection_bg_style(&self) -> StyleId {
        self.bg[4]
    }

    /// Returns theme-derived high-contrast search match styles when registered.
    #[inline]
    pub(crate) const fn find_styles(&self) -> Option<TerminalFindStyles> {
        self.find_styles
    }
}

/// Computes `(passive_bg, active_bg, active_fg)` colors for terminal search matches.
///
/// Passive matches use a soft translucent amber tint preserving readability across Dark and Light
/// canvases. Active matches use a high-opacity amber fill paired with the highest-contrast ink
/// (`card` or `text_body`, nudged if needed so WCAG 2.1 contrast is strictly `>= 4.5:1`).
#[must_use]
pub(crate) fn terminal_find_colors(
    colors: crate::workbench_app::theme::ThemeColors,
    is_dark: bool,
) -> (kpui::prelude::Color, kpui::prelude::Color, kpui::prelude::Color) {
    use super::truecolor::wcag_contrast_ratio;
    use kpui::prelude::Color;

    let passive_alpha = if is_dark { 0.28 } else { 0.20 };
    let active_alpha = 0.95_f32;
    let passive_bg = kpui::kit::with_alpha(colors.warn, passive_alpha);
    let active_bg = kpui::kit::with_alpha(colors.warn, active_alpha);
    let active_bg_rgba = composite_premul_over_opaque(active_bg, colors.card);
    let card_rgba = opaque_color_to_rgba(colors.card);
    let text_rgba = opaque_color_to_rgba(colors.text_body);
    let base_fg_rgba = if wcag_contrast_ratio(card_rgba, active_bg_rgba)
        >= wcag_contrast_ratio(text_rgba, active_bg_rgba)
    {
        card_rgba
    } else {
        text_rgba
    };
    let guarded_fg_rgba =
        enforce_min_contrast(base_fg_rgba, active_bg_rgba, MIN_FIND_ACTIVE_CONTRAST_RATIO);
    let active_fg = Color::from_rgba8_unpremultiplied(
        ((guarded_fg_rgba >> 24) & 0xFF) as u8,
        ((guarded_fg_rgba >> 16) & 0xFF) as u8,
        ((guarded_fg_rgba >> 8) & 0xFF) as u8,
        255,
    );
    (passive_bg, active_bg, active_fg)
}

/// Composites a premultiplied foreground color over an opaque background into `0xRR_GG_BB_FF`.
fn composite_premul_over_opaque(fg: kpui::prelude::Color, bg: kpui::prelude::Color) -> u32 {
    let [fpr, fpg, fpb, fa] = fg.to_rgba8_premul();
    let [br, bg_c, bb, _] = bg.to_rgba8_premul();
    let inv = 255_u16.saturating_sub(u16::from(fa));
    let r = (u16::from(fpr) + (u16::from(br) * inv + 127) / 255).min(255) as u32;
    let g = (u16::from(fpg) + (u16::from(bg_c) * inv + 127) / 255).min(255) as u32;
    let b = (u16::from(fpb) + (u16::from(bb) * inv + 127) / 255).min(255) as u32;
    (r << 24) | (g << 16) | (b << 8) | 0xFF
}

/// Extracts an opaque `Color` into packed `0xRR_GG_BB_FF`.
const fn opaque_color_to_rgba(color: kpui::prelude::Color) -> u32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF
}

/// Registers the fixed 49-style ANSI palette (33 foreground + 16 background) and find styles.
pub(crate) fn register_ansi_palette(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    theme: UiTheme,
    font_size: Px,
) -> Result<AnsiPalette, RegisterError> {
    let dark = matches!(theme, UiTheme::Dark);
    let fg_colors = terminal_fg_colors(
        dark,
        theme.colors().text_body,
        DEFAULT_MIN_CONTRAST_RATIO,
        enforce_min_contrast,
    );
    let bg_colors = terminal_bg_colors(dark);

    let mut fg = [StyleId(0); ANSI_FG_SLOTS];
    for (slot, color) in fg.iter_mut().zip(fg_colors) {
        *slot = chrome::mono_text(setup, color, font_size)?;
    }

    let mut bg = [StyleId(0); ANSI_BG_SLOTS];
    for (slot, color) in bg.iter_mut().zip(bg_colors) {
        *slot = chrome::intern(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(color))
                    .with_font_size(font_size),
            ),
        )?;
    }

    let (passive_bg, active_bg, active_fg) = terminal_find_colors(theme.colors(), dark);
    let find_styles = Some(TerminalFindStyles {
        passive_bg: chrome::intern(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(passive_bg))
                    .with_font_size(font_size),
            ),
        )?,
        active_bg: chrome::intern(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(active_bg))
                    .with_font_size(font_size),
            ),
        )?,
        active_fg: chrome::mono_text(setup, active_fg, font_size)?,
    });

    Ok(AnsiPalette {
        fg,
        bg,
        find_styles,
    })
}

/// Quantizes a packed `0xRR_GG_BB_AA` foreground color onto the fixed `0..=32` palette slots.
///
/// Exact matches on normal ANSI colors (`0..=7`) promote to their bright slots (`9..=16`) when
/// `bold` is active, preserving classic terminal bold-is-bright readability.
#[must_use]
pub(crate) fn quantize_fg_rgba(rgba: u32, bold: bool) -> u8 {
    let alpha = (rgba & 0xFF) as u8;
    if alpha == 0 || rgba == DEFAULT_FG_RGBA {
        return 0;
    }
    let rgb = unpack_rgb(rgba);
    if let Some(ansi_idx) = exact_ansi_match(rgb) {
        let promoted = if bold && ansi_idx < 8 {
            ansi_idx + 8
        } else {
            ansi_idx
        };
        return promoted + 1;
    }
    nearest_fg_slot(rgb)
}

/// Quantizes a packed `0xRR_GG_BB_AA` background color onto `0..=15` or `BG_DEFAULT`.
#[must_use]
pub(crate) fn quantize_bg_rgba(rgba: u32) -> u8 {
    let alpha = (rgba & 0xFF) as u8;
    if alpha == 0 {
        return BG_DEFAULT;
    }
    let rgb = unpack_rgb(rgba);
    if let Some(ansi_idx) = exact_ansi_match(rgb) {
        return ansi_idx;
    }
    nearest_bg_slot(rgb)
}

/// Quantizes an xterm 256-color index (`0..=255`) onto a foreground slot (`1..=32`).
#[cfg(test)]
#[must_use]
pub(crate) fn quantize_xterm_fg(index: u8, bold: bool) -> u8 {
    quantize_fg_rgba(xterm_index_to_rgba(index), bold)
}

/// Quantizes an xterm 256-color index (`0..=255`) onto a background slot (`0..=15`).
#[cfg(test)]
#[must_use]
pub(crate) fn quantize_xterm_bg(index: u8) -> u8 {
    quantize_bg_rgba(xterm_index_to_rgba(index))
}

/// Quantizes a 24-bit RGB truecolor foreground onto the fixed `1..=32` slots.
#[cfg(test)]
#[must_use]
pub(crate) fn quantize_rgb_fg(r: u8, g: u8, b: u8) -> u8 {
    nearest_fg_slot([r, g, b])
}

/// Quantizes a 24-bit RGB truecolor background onto the fixed `0..=15` slots.
#[cfg(test)]
#[must_use]
pub(crate) fn quantize_rgb_bg(r: u8, g: u8, b: u8) -> u8 {
    nearest_bg_slot([r, g, b])
}

/// Converts an xterm 256-color index into packed opaque `0xRR_GG_BB_FF` matching `kode_terminal`.
#[cfg(test)]
#[must_use]
pub(crate) fn xterm_index_to_rgba(index: u8) -> u32 {
    match index {
        0..=15 => {
            let [r, g, b] = CANONICAL_ANSI_RGB[usize::from(index)];
            pack_rgba(r, g, b)
        }
        16..=231 => {
            const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
            let offset = usize::from(index - 16);
            pack_rgba(
                LEVELS[offset / 36],
                LEVELS[(offset / 6) % 6],
                LEVELS[offset % 6],
            )
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            pack_rgba(level, level, level)
        }
    }
}

/// Checks for an exact match against the 16 canonical ANSI reference RGB triples.
fn exact_ansi_match(rgb: [u8; 3]) -> Option<u8> {
    CANONICAL_ANSI_RGB
        .iter()
        .position(|&entry| entry == rgb)
        .map(|idx| idx as u8)
}

/// Maps an arbitrary RGB triple to the nearest foreground palette slot in `1..=32`.
fn nearest_fg_slot(rgb: [u8; 3]) -> u8 {
    let mut best_slot = 1_u8;
    let mut best_dist = u32::MAX;
    for (idx, &candidate) in CANONICAL_ANSI_RGB.iter().enumerate() {
        let dist = weighted_rgb_distance(rgb, candidate);
        if dist < best_dist {
            best_dist = dist;
            best_slot = (1 + idx) as u8;
        }
    }
    for (idx, &candidate) in EXTRA_FG_ANCHORS_RGB.iter().enumerate() {
        let dist = weighted_rgb_distance(rgb, candidate);
        if dist < best_dist {
            best_dist = dist;
            best_slot = (17 + idx) as u8;
        }
    }
    best_slot
}

/// Maps an arbitrary RGB triple to the nearest background palette slot in `0..=15`.
fn nearest_bg_slot(rgb: [u8; 3]) -> u8 {
    let mut best_slot = 0_u8;
    let mut best_dist = u32::MAX;
    for (idx, &candidate) in CANONICAL_ANSI_RGB.iter().enumerate() {
        let dist = weighted_rgb_distance(rgb, candidate);
        if dist < best_dist {
            best_dist = dist;
            best_slot = idx as u8;
        }
    }
    best_slot
}

/// Computes a fast integer perceptual RGB squared distance (weights 2:4:3 for R:G:B).
const fn weighted_rgb_distance(a: [u8; 3], b: [u8; 3]) -> u32 {
    let dr = a[0] as i32 - b[0] as i32;
    let dg = a[1] as i32 - b[1] as i32;
    let db = a[2] as i32 - b[2] as i32;
    (2 * dr * dr + 4 * dg * dg + 3 * db * db) as u32
}

/// Extracts `[r, g, b]` from packed `0xRR_GG_BB_AA`.
const fn unpack_rgb(rgba: u32) -> [u8; 3] {
    [
        ((rgba >> 24) & 0xFF) as u8,
        ((rgba >> 16) & 0xFF) as u8,
        ((rgba >> 8) & 0xFF) as u8,
    ]
}

/// Packs opaque `[r, g, b]` into `0xRR_GG_BB_FF`.
#[cfg(test)]
const fn pack_rgba(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::KodeThemeId;
    use crate::workbench_app::terminal::truecolor::wcag_contrast_ratio;
    use crate::workbench_app::theme::theme_colors_for_preset;

    #[test]
    fn terminal_find_colors_meet_wcag_aa_across_all_12_presets() {
        for preset in KodeThemeId::ALL {
            let is_dark = preset.tokens().dark;
            let colors = theme_colors_for_preset(preset);
            let (passive_bg, active_bg, active_fg) = terminal_find_colors(colors, is_dark);

            // Active match must stand out sharply over passive tint.
            assert!(
                active_bg.alpha() > passive_bg.alpha(),
                "{preset:?}: active alpha {} must exceed passive alpha {}",
                active_bg.alpha(),
                passive_bg.alpha()
            );

            let active_comp = composite_premul_over_opaque(active_bg, colors.card);
            let active_fg_rgba = opaque_color_to_rgba(active_fg);
            let active_ratio = wcag_contrast_ratio(active_fg_rgba, active_comp);
            assert!(
                active_ratio >= MIN_FIND_ACTIVE_CONTRAST_RATIO,
                "{preset:?}: active match contrast {active_ratio:.2} < 4.5"
            );

            let passive_comp = composite_premul_over_opaque(passive_bg, colors.card);
            let body_rgba = opaque_color_to_rgba(colors.text_body);
            let passive_ratio = wcag_contrast_ratio(body_rgba, passive_comp);
            assert!(
                passive_ratio >= MIN_FIND_ACTIVE_CONTRAST_RATIO,
                "{preset:?}: passive match contrast {passive_ratio:.2} < 4.5"
            );
        }
    }
}
