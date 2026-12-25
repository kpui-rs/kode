// @author kongweiguang
#![deny(unsafe_code)]

//! Fixed 49-style ANSI color palette and deterministic color quantization.
//!
//! Registers exactly 33 foreground styles (default + 16 ANSI + 16 quantized chromatic anchors)
//! and 16 background highlight styles per appearance, avoiding dynamic `StyleId` allocation and
//! `256 x 256` pair explosions.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, ColorVal, PaintStyle, Px, StyleEntry, StyleId, ValueState};
use kpui::types::Color;

pub(crate) use super::truecolor::{
    DEFAULT_MIN_CONTRAST_RATIO, enforce_min_contrast,
};
use crate::workbench_app::chrome;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::UiTheme;

/// Number of static foreground `StyleId` slots: default (0) + 16 ANSI + 16 quantized anchors.
pub(crate) const ANSI_FG_SLOTS: usize = 33;

/// Number of static background `StyleId` slots covering the 16 ANSI background tones.
pub(crate) const ANSI_BG_SLOTS: usize = 16;

/// Sentinel `bg_idx` indicating the terminal cell uses the default transparent background.
pub(crate) const BG_DEFAULT: u8 = 0xFF;

/// Canonical default foreground RGBA packed by `kode_terminal::grid`.
pub(crate) const DEFAULT_FG_RGBA: u32 = 0xE6EA_F2FF; // TOKEN-ALLOW: VT100 protocol default foreground RGBA

/// Reference RGB table matching `kode_terminal::grid::vt_ops::ansi_color` (normal 0..7, bright 8..15).
const CANONICAL_ANSI_RGB: [[u8; 3]; ANSI_BG_SLOTS] = [
    [0x00, 0x00, 0x00],
    [0xCD, 0x31, 0x31],
    [0x0D, 0xBC, 0x79],
    [0xE5, 0xE5, 0x10],
    [0x24, 0x72, 0xC8],
    [0xBC, 0x3F, 0xBC],
    [0x11, 0xA8, 0xCD],
    [0xE5, 0xE5, 0xE5],
    [0x66, 0x66, 0x66],
    [0xF1, 0x4C, 0x4C],
    [0x23, 0xD1, 0x8B],
    [0xF5, 0xF5, 0x43],
    [0x3B, 0x8E, 0xEA],
    [0xD6, 0x70, 0xD6],
    [0x29, 0xB8, 0xDB],
    [0xFF, 0xFF, 0xFF],
];

/// Reference RGB anchors for foreground slots 17..=32 (16 quantized chromatic/neutral tones).
const EXTRA_FG_ANCHORS_RGB: [[u8; 3]; 16] = [
    [0xFF, 0x87, 0x00], // orange
    [0xAF, 0x5F, 0x00], // dark orange / amber-brown
    [0xFF, 0xAF, 0x5F], // soft apricot
    [0x00, 0x87, 0x87], // deep teal
    [0x5F, 0xD7, 0xAF], // mint
    [0x87, 0xD7, 0x00], // lime
    [0x5F, 0x87, 0x00], // olive
    [0x00, 0x87, 0xFF], // azure
    [0x5F, 0xD7, 0xFF], // sky
    [0x5F, 0x5F, 0xD7], // indigo
    [0x87, 0x00, 0xFF], // violet
    [0xFF, 0x5F, 0xAF], // pink
    [0xD7, 0x00, 0x5F], // crimson rose
    [0x87, 0x5F, 0x5F], // muted taupe
    [0x9E, 0x9E, 0x9E], // mid gray
    [0xC6, 0xC6, 0xC6], // light neutral gray
];

/// Fixed 49-style ANSI palette for one appearance (33 foreground + 16 background `StyleId`s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AnsiPalette {
    pub(crate) fg: [StyleId; ANSI_FG_SLOTS],
    pub(crate) bg: [StyleId; ANSI_BG_SLOTS],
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
}

/// Pre-registered Dark and Light fixed 49-style ANSI palette pair.
#[allow(
    dead_code,
    reason = "registered by Wave 7B Integration Owner in chrome.rs"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AnsiPaletteSet {
    pub(crate) dark: AnsiPalette,
    pub(crate) light: AnsiPalette,
}

impl AnsiPaletteSet {
    /// Returns the fixed ANSI palette matching the active UI appearance.
    #[allow(
        dead_code,
        reason = "selected by Wave 7B Integration Owner in emit/bottom.rs"
    )]
    pub(crate) const fn get(&self, theme: UiTheme) -> &AnsiPalette {
        match theme {
            UiTheme::Dark => &self.dark,
            UiTheme::Light => &self.light,
        }
    }
}

/// Registers both Dark and Light 49-style ANSI palettes (98 styles total).
#[allow(
    dead_code,
    reason = "registered by Wave 7B Integration Owner in chrome.rs"
)]
pub(crate) fn register_ansi_palette_set(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    font_size: Px,
) -> Result<AnsiPaletteSet, RegisterError> {
    Ok(AnsiPaletteSet {
        dark: register_ansi_palette(setup, UiTheme::Dark, font_size)?,
        light: register_ansi_palette(setup, UiTheme::Light, font_size)?,
    })
}

/// Registers the fixed 49-style ANSI palette (33 foreground + 16 background) for `theme`.
#[allow(
    dead_code,
    reason = "registered by Wave 7B Integration Owner in chrome.rs"
)]
pub(crate) fn register_ansi_palette(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    theme: UiTheme,
    font_size: Px,
) -> Result<AnsiPalette, RegisterError> {
    let fg_colors = theme_fg_colors(theme);
    let bg_colors = theme_bg_colors(theme);

    let mut fg = [StyleId(0); ANSI_FG_SLOTS];
    for (slot, color) in fg.iter_mut().zip(fg_colors) {
        *slot = chrome::text(setup, color, font_size)?;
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

    Ok(AnsiPalette { fg, bg })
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

/// Builds theme-tuned foreground colors for all 33 static slots.
#[allow(
    dead_code,
    reason = "used by register_ansi_palette wired by Wave 7B Integration Owner"
)]
fn theme_fg_colors(theme: UiTheme) -> [Color; ANSI_FG_SLOTS] {
    let default_fg = theme.colors().text_body;
    let bg_rgba = match theme {
        UiTheme::Dark => 0x1E1F_22FF,
        UiTheme::Light => 0xFFFF_FFFF,
    };
    let mut colors = [default_fg; ANSI_FG_SLOTS];
    match theme {
        UiTheme::Dark => {
            for (idx, &[r, g, b]) in CANONICAL_ANSI_RGB.iter().enumerate() {
                let raw = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF;
                let safe = enforce_min_contrast(raw, bg_rgba, DEFAULT_MIN_CONTRAST_RATIO);
                colors[1 + idx] = Color::from_rgba8_unpremultiplied(
                    ((safe >> 24) & 0xFF) as u8,
                    ((safe >> 16) & 0xFF) as u8,
                    ((safe >> 8) & 0xFF) as u8,
                    255,
                );
            }
            for (idx, &[r, g, b]) in EXTRA_FG_ANCHORS_RGB.iter().enumerate() {
                let raw = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF;
                let safe = enforce_min_contrast(raw, bg_rgba, DEFAULT_MIN_CONTRAST_RATIO);
                colors[17 + idx] = Color::from_rgba8_unpremultiplied(
                    ((safe >> 24) & 0xFF) as u8,
                    ((safe >> 16) & 0xFF) as u8,
                    ((safe >> 8) & 0xFF) as u8,
                    255,
                );
            }
        }
        UiTheme::Light => {
            const LIGHT_ANSI: [[u8; 3]; ANSI_BG_SLOTS] = [
                [0x1F, 0x23, 0x28],
                [0xA4, 0x1E, 0x22],
                [0x11, 0x6D, 0x3D],
                [0x8A, 0x63, 0x00],
                [0x09, 0x56, 0xB3],
                [0x82, 0x2B, 0x9C],
                [0x0B, 0x6E, 0x87],
                [0x59, 0x63, 0x6E],
                [0x57, 0x60, 0x6A],
                [0xCF, 0x22, 0x2E],
                [0x1A, 0x7F, 0x37],
                [0x9A, 0x67, 0x00],
                [0x21, 0x8B, 0xFF],
                [0xA4, 0x75, 0xF9],
                [0x1B, 0x7C, 0x83],
                [0x24, 0x29, 0x2F],
            ];
            for (idx, &[r, g, b]) in LIGHT_ANSI.iter().enumerate() {
                let raw = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF;
                let safe = enforce_min_contrast(raw, bg_rgba, DEFAULT_MIN_CONTRAST_RATIO);
                colors[1 + idx] = Color::from_rgba8_unpremultiplied(
                    ((safe >> 24) & 0xFF) as u8,
                    ((safe >> 16) & 0xFF) as u8,
                    ((safe >> 8) & 0xFF) as u8,
                    255,
                );
            }
            for (idx, &[r, g, b]) in EXTRA_FG_ANCHORS_RGB.iter().enumerate() {
                let r = r.saturating_mul(3) / 4;
                let g = g.saturating_mul(3) / 4;
                let b = b.saturating_mul(3) / 4;
                let raw = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF;
                let safe = enforce_min_contrast(raw, bg_rgba, DEFAULT_MIN_CONTRAST_RATIO);
                colors[17 + idx] = Color::from_rgba8_unpremultiplied(
                    ((safe >> 24) & 0xFF) as u8,
                    ((safe >> 16) & 0xFF) as u8,
                    ((safe >> 8) & 0xFF) as u8,
                    255,
                );
            }
        }
    }
    colors
}

/// Builds theme-tuned background highlight colors for all 16 static slots.
#[allow(
    dead_code,
    reason = "used by register_ansi_palette wired by Wave 7B Integration Owner"
)]
fn theme_bg_colors(theme: UiTheme) -> [Color; ANSI_BG_SLOTS] {
    let mut colors = [Color::TRANSPARENT; ANSI_BG_SLOTS];
    match theme {
        UiTheme::Dark => {
            const DARK_BG: [[u8; 3]; ANSI_BG_SLOTS] = [
                [0x18, 0x1A, 0x1F],
                [0x5A, 0x23, 0x26],
                [0x1C, 0x4A, 0x32],
                [0x55, 0x4A, 0x1A],
                [0x1E, 0x3A, 0x5F],
                [0x4B, 0x26, 0x52],
                [0x18, 0x44, 0x52],
                [0x3E, 0x44, 0x51],
                [0x2C, 0x31, 0x3A],
                [0x78, 0x2B, 0x2F],
                [0x22, 0x5F, 0x40],
                [0x6E, 0x60, 0x22],
                [0x26, 0x4F, 0x78],
                [0x63, 0x32, 0x6C],
                [0x1F, 0x59, 0x6B],
                [0x54, 0x5B, 0x66],
            ];
            for (idx, &[r, g, b]) in DARK_BG.iter().enumerate() {
                colors[idx] = Color::from_rgba8_unpremultiplied(r, g, b, 210);
            }
        }
        UiTheme::Light => {
            const LIGHT_BG: [[u8; 3]; ANSI_BG_SLOTS] = [
                [0xD8, 0xDE, 0xE4],
                [0xFF, 0xCE, 0xCB],
                [0xC6, 0xF0, 0xD2],
                [0xFF, 0xE8, 0xA3],
                [0xC8, 0xE1, 0xFF],
                [0xE6, 0xD4, 0xFF],
                [0xC2, 0xEB, 0xF2],
                [0xE8, 0xEC, 0xEF],
                [0xC6, 0xCD, 0xD5],
                [0xFF, 0xB3, 0xAE],
                [0xA7, 0xE6, 0xB8],
                [0xFF, 0xDB, 0x73],
                [0xA2, 0xCC, 0xFF],
                [0xD4, 0xB8, 0xFF],
                [0x9D, 0xDE, 0xE8],
                [0xF3, 0xF5, 0xF7],
            ];
            for (idx, &[r, g, b]) in LIGHT_BG.iter().enumerate() {
                colors[idx] = Color::from_rgba8_unpremultiplied(r, g, b, 220);
            }
        }
    }
    colors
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
