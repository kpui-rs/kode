// @author kongweiguang
#![deny(unsafe_code)]

//! Compatibility bridge projecting `crate::theme::KodeThemeId` into `kpui::kit::ThemeColor`.

pub(crate) mod json_import;

use kpui::kit::ThemeColor;
use kpui::prelude::{Color, Palette};

use crate::theme::KodeThemeId;
use crate::theme::kode_theme_presets::{kode_dark_tokens, kode_light_tokens};
use crate::theme::kode_themes::KodeThemeTokens;

/// Projects any of the 8 built-in `KodeThemeId` presets into `ThemeColors`.
pub(crate) const fn theme_colors_for_preset(preset: KodeThemeId) -> ThemeColors {
    from_kode_tokens(preset.tokens())
}

/// Builds the 64-slot `Palette` for any of the 8 built-in `KodeThemeId` presets.
pub(crate) fn palette_for_preset(preset: KodeThemeId) -> Palette {
    preset.build_palette().to_kpui_theme_color().to_palette()
}

/// Runtime-selectable workbench appearance polarity. Unknown values fall back to Dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum UiTheme {
    #[default]
    Dark,
    Light,
}

impl UiTheme {
    /// Returns the stable route and persistence representation.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Dark => 0,
            Self::Light => 1,
        }
    }

    /// Decodes a route value without panicking on future or corrupted input.
    pub(crate) const fn from_raw(raw: u64) -> Self {
        match raw {
            1 => Self::Light,
            _ => Self::Dark,
        }
    }

    /// Maps this polarity to its canonical built-in Kode theme preset.
    pub(crate) const fn preset(self) -> KodeThemeId {
        match self {
            Self::Dark => KodeThemeId::Dark,
            Self::Light => KodeThemeId::Light,
        }
    }

    /// Returns the complete token table derived from the canonical Kode v5 preset.
    pub(crate) const fn colors(self) -> ThemeColors {
        match self {
            Self::Dark => DARK,
            Self::Light => LIGHT,
        }
    }

    /// Returns the canonical 64-slot `kpui::kit::ThemeColor` table for this appearance.
    pub(crate) fn theme_color(self) -> ThemeColor {
        self.preset().build_palette().to_kpui_theme_color()
    }

    /// Builds the runtime palette strictly from `kpui::kit::ThemeColor` slots `0..64`.
    pub(crate) fn palette(self) -> Palette {
        self.theme_color().to_palette()
    }
}

/// Color facade backed by the single-source `crate::theme` Kode v5 preset tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThemeColors {
    pub(crate) frame: Color,
    pub(crate) dock: Color,
    pub(crate) card: Color,
    pub(crate) card_elevated: Color,
    pub(crate) active_line: Color,
    pub(crate) active_row: Color,
    pub(crate) hover_row: Color,
    pub(crate) active_surface: Color,
    pub(crate) popup: Color,
    pub(crate) popup_border: Color,
    pub(crate) input_bg: Color,
    pub(crate) input_border: Color,
    pub(crate) border_hover: Color,
    pub(crate) divider: Color,
    pub(crate) text_body: Color,
    pub(crate) text_muted: Color,
    pub(crate) text_dim: Color,
    pub(crate) gutter_dim: Color,
    pub(crate) gutter_active: Color,
    pub(crate) accent: Color,
    pub(crate) accent_fill: Color,
    pub(crate) accent_hover: Color,
    pub(crate) accent_active: Color,
    pub(crate) accent_soft: Color,
    pub(crate) selection_bg: Color,
    pub(crate) selection_fg: Color,
    pub(crate) syn_comment: Color,
    pub(crate) syn_keyword: Color,
    pub(crate) syn_type: Color,
    pub(crate) syn_fn: Color,
    pub(crate) syn_string: Color,
    pub(crate) syn_num: Color,
    pub(crate) syn_attr: Color,
    pub(crate) err: Color,
    pub(crate) warn: Color,
    pub(crate) git_a: Color,
    pub(crate) git_m: Color,
    pub(crate) git_d: Color,
    pub(crate) danger_bg: Color,
    pub(crate) close_hover: Color,
    pub(crate) tab_underline: Color,
    pub(crate) switch_off: Color,
    pub(crate) switch_on: Color,
}

/// Projects raw canonical Kode v5 tokens into the flat compatibility `ThemeColors` view.
const fn from_kode_tokens(t: KodeThemeTokens) -> ThemeColors {
    let ink_alpha = if t.dark {
        rgba(0xFF, 0xFF, 0xFF, 13) // TOKEN-ALLOW: theme compatibility layer
    } else {
        rgba(0x00, 0x00, 0x00, 10) // TOKEN-ALLOW: theme compatibility layer
    };
    let active_alpha = if t.dark {
        rgba(0xFF, 0xFF, 0xFF, 20) // TOKEN-ALLOW: theme compatibility layer
    } else {
        rgba(0x00, 0x00, 0x00, 18) // TOKEN-ALLOW: theme compatibility layer
    };
    let accent_soft = if t.dark {
        rgba(0x4C, 0x9E, 0xFF, 38) // TOKEN-ALLOW: theme compatibility layer
    } else {
        rgba(0x00, 0x5B, 0xBF, 28) // TOKEN-ALLOW: theme compatibility layer
    };
    let accent_hover = if t.dark {
        rgb(0x32, 0x85, 0xE6) // TOKEN-ALLOW: theme compatibility layer
    } else {
        rgb(0x00, 0x4F, 0xA6) // TOKEN-ALLOW: theme compatibility layer
    };
    let accent_active = if t.dark {
        rgb(0x16, 0x5F, 0xB8) // TOKEN-ALLOW: theme compatibility layer
    } else {
        rgb(0x00, 0x40, 0x88) // TOKEN-ALLOW: theme compatibility layer
    };
    ThemeColors {
        frame: t.frame,
        dock: t.chrome,
        card: t.card,
        card_elevated: t.popup,
        active_line: t.caret_row,
        active_row: t.selected,
        hover_row: ink_alpha,
        active_surface: active_alpha,
        popup: t.popup,
        popup_border: t.border,
        input_bg: t.input_bg,
        input_border: t.border,
        border_hover: t.accent,
        divider: t.divider,
        text_body: t.text,
        text_muted: t.muted,
        text_dim: t.dim,
        gutter_dim: t.gutter_idle,
        gutter_active: t.gutter_cur,
        accent: t.accent,
        accent_fill: t.accent_fill,
        accent_hover,
        accent_active,
        accent_soft,
        selection_bg: t.selected,
        selection_fg: t.ident,
        syn_comment: t.syntax.cmt,
        syn_keyword: t.syntax.kw,
        syn_type: t.syntax.ty,
        syn_fn: t.syntax.fn_name,
        syn_string: t.syntax.str_lit,
        syn_num: t.syntax.num,
        syn_attr: t.syntax.attr,
        err: t.error,
        warn: t.warning,
        git_a: t.git_add,
        git_m: t.git_mod,
        git_d: t.git_del,
        danger_bg: t.close_hover,
        close_hover: t.close_hover,
        tab_underline: t.tab_underline,
        switch_off: t.border,
        switch_on: t.accent_fill,
    }
}

/// Flagship `Kode Dark` tokens projected from `crate::theme::kode_theme_presets`.
pub(crate) const DARK: ThemeColors = from_kode_tokens(kode_dark_tokens());

/// Flagship `Kode Light` tokens projected from `crate::theme::kode_theme_presets`.
pub(crate) const LIGHT: ThemeColors = from_kode_tokens(kode_light_tokens());

/// Creates an opaque color from hexadecimal RGB channels.
pub(crate) const fn rgb(red: u8, green: u8, blue: u8) -> Color { // TOKEN-ALLOW: theme color constructor
    Color::from_rgba8_unpremultiplied(red, green, blue, 255) // TOKEN-ALLOW: theme color constructor
}

/// Creates a translucent color from straight RGBA8 channels.
pub(crate) const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Color { // TOKEN-ALLOW: theme color constructor
    Color::from_rgba8_unpremultiplied(red, green, blue, alpha) // TOKEN-ALLOW: theme color constructor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_tokens_match_canonical_kode_v5_ssot() {
        assert_eq!(DARK.frame, rgb(0x1E, 0x1F, 0x23));
        assert_eq!(DARK.dock, rgb(0x24, 0x25, 0x2A));
        assert_eq!(DARK.card, rgb(0x29, 0x2A, 0x30));
        assert_eq!(DARK.close_hover, rgb(0xFC, 0x47, 0x41));
        assert_eq!(LIGHT.frame, rgb(0xE6, 0xE7, 0xEB));
        assert_eq!(LIGHT.dock, rgb(0xF2, 0xF2, 0xF4));
        assert_eq!(LIGHT.card, rgb(0xFF, 0xFF, 0xFF));
        assert_ne!(DARK, LIGHT);
        assert_ne!(UiTheme::Dark.palette(), UiTheme::Light.palette());
    }

    #[test]
    fn every_runtime_palette_populates_all_64_theme_color_slots() {
        for theme in [UiTheme::Dark, UiTheme::Light] {
            let palette = theme.palette();
            let tc = theme.theme_color();
            for slot in 0..64_u16 {
                let id = kpui::kit::ThemeTokenId(slot);
                assert_eq!(palette.get(id), tc.slot(id));
            }
        }
    }
}
