// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical terminal ANSI 16 + 16 quantized chromatic anchor color tables and palette builders.
//!
//! Centralized under `apps/kode/src/theme/` so raw RGB color literals stay inside the theme layer
//! rather than scattering across terminal rendering modules.

use kpui::prelude::Color;

/// Number of static foreground `StyleId` slots: default (0) + 16 ANSI + 16 quantized anchors.
pub(crate) const TERMINAL_ANSI_FG_SLOTS: usize = 33;

/// Number of static background `StyleId` slots covering the 16 ANSI background tones.
pub(crate) const TERMINAL_ANSI_BG_SLOTS: usize = 16;

/// Canonical default foreground RGBA packed by `kode_terminal::grid`.
pub(crate) const DEFAULT_TERM_FG_RGBA: u32 = 0xE6EA_F2FF;

/// Default dark terminal surface background used for WCAG contrast guarding.
/// Matches the shared dark editor/terminal card surface (#292A30) from plan B1.
pub(crate) const DEFAULT_DARK_TERM_BG_RGBA: u32 = 0x292A_30FF;

/// Default light terminal surface background used for WCAG contrast guarding.
pub(crate) const DEFAULT_LIGHT_TERM_BG_RGBA: u32 = 0xFFFF_FFFF;

/// Opaque black fallback foreground when VT100 inverse-video swaps a transparent background.
pub(crate) const INVERSE_BLACK_RGBA: u32 = 0x0000_00FF;

/// RGB white bitmask preserving the caller's alpha byte for contrast fallback.
pub(crate) const WHITE_RGB_MASK: u32 = 0xFFFF_FF00;

/// Reference RGB table matching `kode_terminal::grid::vt_ops::ansi_color` (normal 0..7, bright 8..15).
pub(crate) const CANONICAL_ANSI_RGB: [[u8; 3]; TERMINAL_ANSI_BG_SLOTS] = [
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
pub(crate) const EXTRA_FG_ANCHORS_RGB: [[u8; 3]; 16] = [
    [0xFF, 0x87, 0x00],
    [0xAF, 0x5F, 0x00],
    [0xFF, 0xAF, 0x5F],
    [0x00, 0x87, 0x87],
    [0x5F, 0xD7, 0xAF],
    [0x87, 0xD7, 0x00],
    [0x5F, 0x87, 0x00],
    [0x00, 0x87, 0xFF],
    [0x5F, 0xD7, 0xFF],
    [0x5F, 0x5F, 0xD7],
    [0x87, 0x00, 0xFF],
    [0xFF, 0x5F, 0xAF],
    [0xD7, 0x00, 0x5F],
    [0x87, 0x5F, 0x5F],
    [0x9E, 0x9E, 0x9E],
    [0xC6, 0xC6, 0xC6],
];

const LIGHT_ANSI_RGB: [[u8; 3]; TERMINAL_ANSI_BG_SLOTS] = [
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

const DARK_BG_RGB: [[u8; 3]; TERMINAL_ANSI_BG_SLOTS] = [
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

const LIGHT_BG_RGB: [[u8; 3]; TERMINAL_ANSI_BG_SLOTS] = [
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

/// Builds theme-tuned foreground colors for all 33 static terminal palette slots.
///
/// Accepts `guard_contrast` as a callback so the theme layer never depends upward on
/// `workbench_app::terminal::truecolor`.
#[allow(
    dead_code,
    reason = "used by register_ansi_palette wired by Wave 7B Integration Owner"
)]
pub(crate) fn terminal_fg_colors(
    dark: bool,
    default_fg: Color,
    min_ratio: f32,
    guard_contrast: impl Fn(u32, u32, f32) -> u32,
) -> [Color; TERMINAL_ANSI_FG_SLOTS] {
    let bg_rgba = if dark {
        DEFAULT_DARK_TERM_BG_RGBA
    } else {
        DEFAULT_LIGHT_TERM_BG_RGBA
    };
    let ansi_table = if dark {
        &CANONICAL_ANSI_RGB
    } else {
        &LIGHT_ANSI_RGB
    };
    let mut colors = [default_fg; TERMINAL_ANSI_FG_SLOTS];
    for (idx, &[r, g, b]) in ansi_table.iter().enumerate() {
        let raw = pack_opaque_rgba(r, g, b);
        colors[1 + idx] = unpack_opaque_color(guard_contrast(raw, bg_rgba, min_ratio));
    }
    for (idx, &[r, g, b]) in EXTRA_FG_ANCHORS_RGB.iter().enumerate() {
        let (r, g, b) = if dark {
            (r, g, b)
        } else {
            (
                r.saturating_mul(3) / 4,
                g.saturating_mul(3) / 4,
                b.saturating_mul(3) / 4,
            )
        };
        let raw = pack_opaque_rgba(r, g, b);
        colors[17 + idx] = unpack_opaque_color(guard_contrast(raw, bg_rgba, min_ratio));
    }
    colors
}

/// Builds theme-tuned translucent background highlight colors for all 16 ANSI slots.
#[allow(
    dead_code,
    reason = "used by register_ansi_palette wired by Wave 7B Integration Owner"
)]
pub(crate) fn terminal_bg_colors(dark: bool) -> [Color; TERMINAL_ANSI_BG_SLOTS] {
    let (table, alpha) = if dark {
        (&DARK_BG_RGB, 210)
    } else {
        (&LIGHT_BG_RGB, 220)
    };
    let mut colors = [Color::TRANSPARENT; TERMINAL_ANSI_BG_SLOTS];
    for (idx, &[r, g, b]) in table.iter().enumerate() {
        colors[idx] = Color::from_rgba8_unpremultiplied(r, g, b, alpha);
    }
    colors
}

const fn pack_opaque_rgba(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xFF
}

const fn unpack_opaque_color(rgba: u32) -> Color {
    Color::from_rgba8_unpremultiplied(
        ((rgba >> 24) & 0xFF) as u8,
        ((rgba >> 16) & 0xFF) as u8,
        ((rgba >> 8) & 0xFF) as u8,
        255,
    )
}
