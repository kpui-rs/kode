// @author kongweiguang
#![deny(unsafe_code)]

//! Theme-layer color constructors, compatibility tint derivations, and JSONC fallback colors.

use kpui::prelude::Color;

use crate::theme::kode_themes::KodeThemeTokens;

/// Derived interaction tint colors projected for the legacy `ThemeColors` facade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompatAccentTints {
    pub(crate) active_surface: Color,
    pub(crate) accent_soft: Color,
    pub(crate) accent_hover: Color,
    pub(crate) accent_active: Color,
}

/// Computes dark/light interaction tint overlays matching the canonical Kode v5 palette.
pub(crate) const fn compat_accent_tints(t: KodeThemeTokens) -> CompatAccentTints {
    if t.dark {
        CompatAccentTints {
            active_surface: rgba(0xFF, 0xFF, 0xFF, 20),
            accent_soft: rgba(0x4C, 0x9E, 0xFF, 38),
            accent_hover: rgb(0x32, 0x85, 0xE6),
            accent_active: rgb(0x16, 0x5F, 0xB8),
        }
    } else {
        CompatAccentTints {
            active_surface: rgba(0x00, 0x00, 0x00, 18),
            accent_soft: rgba(0x00, 0x5B, 0xBF, 28),
            accent_hover: rgb(0x00, 0x4F, 0xA6),
            accent_active: rgb(0x00, 0x40, 0x88),
        }
    }
}

/// Fallback editor background when a custom JSONC theme omits `editor.background`.
pub(crate) const fn import_fallback_editor_bg(is_light: bool) -> Color {
    if is_light {
        rgb(0xFF, 0xFF, 0xFF)
    } else {
        rgb(0x29, 0x2A, 0x30)
    }
}

/// Fallback sidebar mix target when a custom JSONC theme omits `sideBar.background`.
pub(crate) const fn import_fallback_sidebar_target(is_dark: bool) -> Color {
    if is_dark {
        rgb(0x3A, 0x3B, 0x3D)
    } else {
        rgb(0xE8, 0xE9, 0xEC)
    }
}

/// Fallback foreground when a custom JSONC theme omits `editor.foreground`.
pub(crate) const fn import_fallback_foreground(is_dark: bool) -> Color {
    if is_dark {
        rgb(0xDC, 0xDE, 0xE0)
    } else {
        rgb(0x1B, 0x1E, 0x23)
    }
}

/// Fallback accent color when a custom JSONC theme omits `focusBorder`.
pub(crate) const fn import_fallback_accent(is_dark: bool) -> Color {
    if is_dark {
        rgb(0x4C, 0x9E, 0xFF)
    } else {
        rgb(0x00, 0x5B, 0xBF)
    }
}

/// Parses a `#RGB`, `#RRGGBB`, or `#RRGGBBAA` hex color string into an opaque `Color`.
pub(crate) fn parse_hex_rgb(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(rgb(r, g, b))
        }
        6 | 8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(rgb(r, g, b))
        }
        _ => None,
    }
}

/// Creates an opaque color from hexadecimal RGB channels.
pub(crate) const fn rgb(red: u8, green: u8, blue: u8) -> Color {
    Color::from_rgba8_unpremultiplied(red, green, blue, 255)
}

/// Creates a translucent color from straight RGBA8 channels.
pub(crate) const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Color {
    Color::from_rgba8_unpremultiplied(red, green, blue, alpha)
}
