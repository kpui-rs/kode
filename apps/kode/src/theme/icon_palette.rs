// @author kongweiguang
#![deny(unsafe_code)]

//! Maps Kode's 12 built-in theme variants onto Dark/Light/High-Contrast icon palettes.

use kpui::prelude::Color;

use super::kode_themes::{KodeThemeId, KodeThemeTokens};
use crate::icons::palette::{IconPalette, IconVariant};

/// Returns the icon variant matching one built-in Kode theme preset.
pub(crate) const fn variant_for_preset(preset: KodeThemeId) -> IconVariant {
    if preset.is_dark() {
        IconVariant::Dark
    } else {
        IconVariant::Light
    }
}

/// Returns the icon variant for derived tokens, preserving polarity and contrast intent.
pub(crate) fn variant_for_tokens(raw: &KodeThemeTokens) -> IconVariant {
    let dark = raw.dark;
    match (dark, is_high_contrast(raw)) {
        (true, false) => IconVariant::Dark,
        (true, true) => IconVariant::HighContrastDark,
        (false, false) => IconVariant::Light,
        (false, true) => IconVariant::HighContrastLight,
    }
}

/// Returns the full `IconPalette` tokens for one built-in Kode theme preset.
pub(crate) const fn palette_for_preset(preset: KodeThemeId) -> IconPalette {
    IconPalette::for_variant(variant_for_preset(preset))
}

/// Returns the full `IconPalette` tokens derived from arbitrary theme tokens.
pub(crate) fn palette_for_tokens(raw: &KodeThemeTokens) -> IconPalette {
    IconPalette::for_variant(variant_for_tokens(raw))
}

/// Detects Kode's two accessibility presets from their pure-ink contrast anchors.
pub(crate) fn is_high_contrast(raw: &KodeThemeTokens) -> bool {
    if raw.dark {
        raw.ident == Color::WHITE
    } else {
        raw.text == Color::BLACK
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies all 12 variants map to the expected polarity icon palette.
    #[test]
    fn all_presets_cover_dark_light_and_high_contrast_palettes() {
        assert_eq!(variant_for_preset(KodeThemeId::KodeDark), IconVariant::Dark);
        assert_eq!(variant_for_preset(KodeThemeId::IdeaDark), IconVariant::Dark);
        assert_eq!(variant_for_preset(KodeThemeId::FleetDark), IconVariant::Dark);
        assert_eq!(variant_for_preset(KodeThemeId::ZedDark), IconVariant::Dark);
        assert_eq!(variant_for_preset(KodeThemeId::ObsidianDark), IconVariant::Dark);
        assert_eq!(variant_for_preset(KodeThemeId::KodeLight), IconVariant::Light);
        assert_eq!(variant_for_preset(KodeThemeId::IdeaLight), IconVariant::Light);
        assert_eq!(variant_for_preset(KodeThemeId::FleetLight), IconVariant::Light);
        assert_eq!(variant_for_preset(KodeThemeId::ClaudeLight), IconVariant::Light);
        assert_eq!(variant_for_preset(KodeThemeId::ObsidianLight), IconVariant::Light);
        for preset in KodeThemeId::ALL {
            let tokens = preset.tokens();
            assert_eq!(variant_for_tokens(&tokens), variant_for_preset(preset));
            let palette = palette_for_preset(preset);
            assert_ne!(palette.sheet, Color::TRANSPARENT);
            let folder_body = palette.folder_body.to_rgba8_premul();
            assert!(
                folder_body[2] >= folder_body[0],
                "{preset:?} folder fill must stay cool slate, not warm yellow"
            );
            assert!(
                u16::from(folder_body[2]) - u16::from(folder_body[0]) <= 32,
                "{preset:?} folder fill must remain a muted slate tone"
            );
        }
    }
}
