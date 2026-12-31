// @author kongweiguang
#![deny(unsafe_code)]

//! Kode v5 design-system metrics, 6-family / 12-variant externalized JSONC themes, and watcher.

pub(crate) mod compat_colors;
pub(crate) mod icon_palette;
pub(crate) mod kode_theme_family;
pub(crate) mod kode_theme_json;
pub(crate) mod kode_theme_manager;
pub(crate) mod kode_theme_presets;
pub(crate) mod kode_theme_presets_light;
pub(crate) mod kode_theme_surfaces;
pub(crate) mod kode_themes;
pub(crate) mod metrics;
pub(crate) mod project_badges;
pub(crate) mod terminal_palette;
pub(crate) mod theme_catalog;
pub(crate) mod theme_watch;

#[cfg(test)]
mod light_wcag_tests;
#[cfg(test)]
mod tests;

pub(crate) use kode_theme_family::KodeThemeFamily;
pub(crate) use kode_theme_json::{
    ParsedTheme, ThemeJsonError, parse_custom_theme_json, parse_custom_theme_jsonc,
};
pub(crate) use kode_theme_manager::ThemeManager;
pub(crate) use kode_themes::{
    DELETED_DARK, DELETED_LIGHT, DiffShade, KodePalette, KodeThemeId, KodeThemeTokens,
    SyntaxPalette, ThemePreference,
};
pub(crate) use theme_catalog::{
    CatalogThemeEntry, MAX_INCLUDE_DEPTH, MAX_THEME_BYTES, ThemeCatalogSnapshot,
    builtin_theme_jsonc, load_builtin_theme_from_jsonc, load_theme_file_with_includes,
};
pub(crate) use theme_watch::{THEME_WATCH_DEBOUNCE, ThemeWatcher};
