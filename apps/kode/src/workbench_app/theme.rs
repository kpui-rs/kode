// @author kongweiguang

//! Exact v7 Dark and Light design tokens shared by native styles and runtime palettes.

use kpui::kit::ThemeTokens;
use kpui::prelude::{Color, Palette, ThemeTokenId};

/// Runtime-selectable v7 appearance. Unknown persisted values safely fall back to Dark.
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

    /// Returns the complete token table for this appearance.
    pub(crate) const fn colors(self) -> ThemeColors {
        match self {
            Self::Dark => DARK,
            Self::Light => LIGHT,
        }
    }

    /// Builds the runtime palette with core KPUI slots and every v7 color token populated.
    pub(crate) fn palette(self) -> Palette {
        let colors = self.colors();
        let mut palette = Palette::new();
        let core = [
            (ThemeTokenId::BACKGROUND, colors.frame),
            (ThemeTokenId::SURFACE, colors.card),
            (ThemeTokenId::FOREGROUND, colors.text_body),
            (ThemeTokenId::PRIMARY, colors.accent),
            (ThemeTokenId::BORDER, colors.popup_border),
            (ThemeTokenId::ACCENT, colors.active_row),
            (ThemeTokenId::DANGER, colors.err),
            (ThemeTokens::MUTED_TOKEN, colors.text_muted),
            (ThemeTokens::WARNING_TOKEN, colors.warn),
            (ThemeTokens::SELECTION_BACKGROUND_TOKEN, colors.selection_bg),
        ];
        for (token, color) in core.into_iter().chain(colors.entries()) {
            let _ = palette.set(token, color);
        }
        palette
    }
}

/// Every color used by the v7 shell, stored as validated opaque sRGB values.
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
    pub(crate) switch_off: Color,
    pub(crate) switch_on: Color,
}

impl ThemeColors {
    /// Returns custom palette entries after the ten standardized KPUI slots.
    pub(crate) const fn entries(self) -> [(ThemeTokenId, Color); 28] {
        [
            (ThemeTokenId(16), self.dock),
            (ThemeTokenId(17), self.card_elevated),
            (ThemeTokenId(18), self.active_line),
            (ThemeTokenId(19), self.hover_row),
            (ThemeTokenId(20), self.popup),
            (ThemeTokenId(21), self.input_bg),
            (ThemeTokenId(22), self.input_border),
            (ThemeTokenId(23), self.divider),
            (ThemeTokenId(24), self.text_dim),
            (ThemeTokenId(25), self.gutter_dim),
            (ThemeTokenId(26), self.gutter_active),
            (ThemeTokenId(27), self.accent_fill),
            (ThemeTokenId(28), self.accent_soft),
            (ThemeTokenId(29), self.selection_fg),
            (ThemeTokenId(30), self.syn_comment),
            (ThemeTokenId(31), self.syn_keyword),
            (ThemeTokenId(32), self.syn_type),
            (ThemeTokenId(33), self.syn_fn),
            (ThemeTokenId(34), self.syn_string),
            (ThemeTokenId(35), self.syn_num),
            (ThemeTokenId(36), self.syn_attr),
            (ThemeTokenId(37), self.git_a),
            (ThemeTokenId(38), self.git_m),
            (ThemeTokenId(39), self.git_d),
            (ThemeTokenId(40), self.danger_bg),
            (ThemeTokenId(41), self.switch_off),
            (ThemeTokenId(42), self.switch_on),
            (ThemeTokenId(43), self.popup_border),
        ]
    }
}

/// Dark tokens copied channel-for-channel from prototype lines 9–60.
pub(crate) const DARK: ThemeColors = ThemeColors {
    frame: rgb(0x12, 0x14, 0x19),
    dock: rgb(0x16, 0x19, 0x1f),
    card: rgb(0x18, 0x1b, 0x21),
    card_elevated: rgb(0x1d, 0x21, 0x29),
    active_line: rgb(0x1f, 0x23, 0x2b),
    active_row: rgb(0x26, 0x2d, 0x3a),
    hover_row: rgba(0xff, 0xff, 0xff, 16),
    active_surface: rgba(0xff, 0xff, 0xff, 28),
    popup: rgb(0x21, 0x25, 0x2e),
    popup_border: rgb(0x36, 0x3e, 0x4d),
    input_bg: rgb(0x13, 0x16, 0x1c),
    input_border: rgb(0x2e, 0x35, 0x43),
    border_hover: rgb(0x4a, 0x55, 0x6a),
    divider: rgba(0xff, 0xff, 0xff, 17),
    text_body: rgb(0xd8, 0xdc, 0xe3),
    text_muted: rgb(0x9b, 0xa3, 0xb1),
    text_dim: rgb(0x73, 0x7c, 0x8c),
    gutter_dim: rgb(0x85, 0x8f, 0xa0),
    gutter_active: rgb(0xd0, 0xd6, 0xe0),
    accent: rgb(0x5b, 0x9b, 0xf0),
    accent_fill: rgb(0x2e, 0x64, 0xb5),
    accent_hover: rgb(0x3a, 0x74, 0xc8),
    accent_active: rgb(0x25, 0x53, 0x99),
    accent_soft: rgba(0x5b, 0x9b, 0xf0, 41),
    selection_bg: rgb(0x2b, 0x46, 0x6e),
    selection_fg: rgb(0xf0, 0xf4, 0xfa),
    syn_comment: rgb(0x90, 0x99, 0xa8),
    syn_keyword: rgb(0xdf, 0x9a, 0x68),
    syn_type: rgb(0x6e, 0xda, 0xd6),
    syn_fn: rgb(0x78, 0xbd, 0xf5),
    syn_string: rgb(0x7e, 0xb8, 0x94),
    syn_num: rgb(0xc8, 0x98, 0xca),
    syn_attr: rgb(0xe4, 0xce, 0x7b),
    err: rgb(0xf2, 0x80, 0x80),
    warn: rgb(0xe5, 0xbe, 0x6a),
    git_a: rgb(0x63, 0xc2, 0xa3),
    git_m: rgb(0x72, 0xa8, 0xf0),
    git_d: rgb(0xec, 0x83, 0x70),
    danger_bg: rgb(0xc4, 0x2b, 0x1c),
    switch_off: rgb(0x35, 0x3c, 0x4a),
    switch_on: rgb(0x2f, 0x9a, 0xe0),
};

/// Light tokens copied channel-for-channel from prototype lines 62–110.
pub(crate) const LIGHT: ThemeColors = ThemeColors {
    frame: rgb(0xe7, 0xea, 0xee),
    dock: rgb(0xf2, 0xf4, 0xf7),
    card: rgb(0xfb, 0xfb, 0xfd),
    card_elevated: rgb(0xff, 0xff, 0xff),
    active_line: rgb(0xef, 0xf2, 0xf7),
    active_row: rgb(0xe2, 0xe9, 0xf5),
    hover_row: rgba(0x10, 0x18, 0x28, 22),
    active_surface: rgba(0x10, 0x18, 0x28, 36),
    popup: rgb(0xff, 0xff, 0xff),
    popup_border: rgb(0xcf, 0xd5, 0xdf),
    input_bg: rgb(0xff, 0xff, 0xff),
    input_border: rgb(0xcb, 0xd2, 0xdc),
    border_hover: rgb(0x98, 0xa2, 0xb3),
    divider: rgba(0x10, 0x18, 0x28, 22),
    text_body: rgb(0x22, 0x26, 0x2e),
    text_muted: rgb(0x52, 0x5a, 0x66),
    text_dim: rgb(0x6e, 0x77, 0x87),
    gutter_dim: rgb(0x60, 0x68, 0x75),
    gutter_active: rgb(0x22, 0x26, 0x2e),
    accent: rgb(0x24, 0x63, 0xd4),
    accent_fill: rgb(0x24, 0x63, 0xd4),
    accent_hover: rgb(0x1e, 0x57, 0xc0),
    accent_active: rgb(0x19, 0x48, 0xa3),
    accent_soft: rgba(0x24, 0x63, 0xd4, 31),
    selection_bg: rgb(0xc8, 0xdc, 0xf9),
    selection_fg: rgb(0x18, 0x20, 0x30),
    syn_comment: rgb(0x5a, 0x63, 0x72),
    syn_keyword: rgb(0xa8, 0x4a, 0x1a),
    syn_type: rgb(0x0f, 0x6d, 0x72),
    syn_fn: rgb(0x1d, 0x56, 0xb3),
    syn_string: rgb(0x1d, 0x6b, 0x44),
    syn_num: rgb(0x7a, 0x3a, 0x8c),
    syn_attr: rgb(0x7d, 0x5b, 0x00),
    err: rgb(0xc2, 0x37, 0x3a),
    warn: rgb(0x9a, 0x62, 0x00),
    git_a: rgb(0x16, 0x80, 0x5f),
    git_m: rgb(0x24, 0x63, 0xd4),
    git_d: rgb(0xc4, 0x43, 0x2f),
    danger_bg: rgb(0xc4, 0x2b, 0x1c),
    switch_off: rgb(0xcb, 0xd2, 0xdc),
    switch_on: rgb(0x24, 0x63, 0xd4),
};

/// Creates an opaque color from the prototype's hexadecimal channels.
pub(crate) const fn rgb(red: u8, green: u8, blue: u8) -> Color {
    Color::from_rgba8_unpremultiplied(red, green, blue, 255)
}

/// Creates a translucent color using the prototype's rounded alpha channel.
pub(crate) const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Color {
    Color::from_rgba8_unpremultiplied(red, green, blue, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_tokens_are_exact_and_distinct() {
        assert_eq!(DARK.frame, rgb(0x12, 0x14, 0x19));
        assert_eq!(DARK.accent_fill, rgb(0x2e, 0x64, 0xb5));
        assert_eq!(DARK.syn_attr, rgb(0xe4, 0xce, 0x7b));
        assert_eq!(LIGHT.frame, rgb(0xe7, 0xea, 0xee));
        assert_eq!(LIGHT.accent_fill, rgb(0x24, 0x63, 0xd4));
        assert_eq!(LIGHT.syn_attr, rgb(0x7d, 0x5b, 0x00));
        assert_ne!(DARK, LIGHT);
        assert_ne!(UiTheme::Dark.palette(), UiTheme::Light.palette());
    }

    #[test]
    fn every_runtime_palette_contains_all_v7_entries() {
        for theme in [UiTheme::Dark, UiTheme::Light] {
            let palette = theme.palette();
            for (token, expected) in theme.colors().entries() {
                assert_eq!(palette.get(token), Some(expected));
            }
        }
    }
}
