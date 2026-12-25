// @author kongweiguang
#![deny(unsafe_code)]

//! Kode v5 design-system metrics, 8 built-in themes, derived palettes, and custom JSON loading.

pub(crate) mod kode_theme_json;
pub(crate) mod kode_theme_presets;
pub(crate) mod kode_themes;
pub(crate) mod metrics;

#[cfg(test)]
mod tests;

pub(crate) use kode_theme_json::{ThemeJsonError, parse_custom_theme_json};
pub(crate) use kode_themes::{
    DELETED_DARK, DELETED_LIGHT, DiffShade, KodePalette, KodeThemeId, KodeThemeTokens,
    SyntaxPalette, ThemeManager, ThemePreference,
};
