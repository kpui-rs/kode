// @author kongweiguang
#![deny(unsafe_code)]

//! Custom Theme JSON/JSONC importer (comments, trailing commas, VS Code `colors` compatibility,
//! missing panel slot derivation, and luminance contrast floor).

use kode_core::workbench::{JsonValue, JsoncParser};
use kpui::kit::{ensure_contrast, mix};
use kpui::prelude::Color;

use crate::theme::compat_colors::{
    import_fallback_accent, import_fallback_editor_bg, import_fallback_foreground,
    import_fallback_sidebar_target, parse_hex_rgb,
};

/// Imported semantic palette derived from a custom Theme JSON/JSONC file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImportedThemePalette {
    pub(crate) frame: Color,
    pub(crate) chrome: Color,
    pub(crate) card: Color,
    pub(crate) popup: Color,
    pub(crate) text: Color,
    pub(crate) muted: Color,
    pub(crate) accent: Color,
    pub(crate) selection: Color,
}

/// Complete result of parsing and validating one custom theme JSON/JSONC file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CustomThemeImportResult {
    pub(crate) name: String,
    pub(crate) is_dark: bool,
    pub(crate) palette: ImportedThemePalette,
    pub(crate) warnings: Vec<String>,
}

/// Safely reads and imports a custom theme JSONC file strictly confined to `allowed_root`.
#[allow(dead_code, reason = "Public importer helper paired with WP-BASE-1b ThemeCatalog")]
pub(crate) fn import_custom_theme_file(
    path: &std::path::Path,
    allowed_root: &std::path::Path,
) -> Result<crate::theme::ParsedTheme, String> {
    let fallback = crate::theme::KodePalette::build(crate::theme::KodeThemeId::KodeDark.tokens());
    crate::theme::load_theme_file_with_includes(path, allowed_root, &fallback)
        .map_err(|err| err.to_string())
}

/// Imports a custom JSON/JSONC theme document without ever panicking on malformed input.
///
/// Reuses `kode_core::workbench::JsoncParser` (zero `serde_json` dependency in `apps/kode`),
/// derives missing chrome/sidebar slots cleanly, and enforces readable `text`/`card` contrast.
pub(crate) fn import_custom_theme_jsonc(raw: &str) -> Result<CustomThemeImportResult, String> {
    let decoded = kode_core::decode_text_input(raw);
    let parsed = JsoncParser
        .parse(decoded)
        .map_err(|err| format!("theme JSONC parse failed: {err}"))?; // I18N-ALLOW: internal theme JSONC parse diagnostic
    let name = parsed
        .get("name")
        .and_then(JsonValue::as_str)
        .unwrap_or("Custom Imported Theme")
        .to_owned();
    let type_str = parsed
        .get("type")
        .and_then(JsonValue::as_str)
        .unwrap_or("dark");
    let colors_obj = parsed.get("colors");
    let mut warnings = Vec::new();

    let editor_bg = read_color(colors_obj, "editor.background").unwrap_or_else(|| {
        warnings.push("missing editor.background; derived default".to_owned());
        import_fallback_editor_bg(type_str.eq_ignore_ascii_case("light"))
    });
    let is_dark = if parsed.get("type").is_some() {
        !type_str.eq_ignore_ascii_case("light")
    } else {
        relative_luminance(editor_bg) < 0.45
    };

    let sidebar_bg = read_color(colors_obj, "sideBar.background").unwrap_or_else(|| {
        warnings.push("missing sideBar.background; derived from editor.background".to_owned());
        let target = import_fallback_sidebar_target(is_dark);
        mix(editor_bg, target, 0.25)
    });
    let raw_fg = read_color(colors_obj, "editor.foreground").unwrap_or_else(|| {
        warnings.push("missing editor.foreground; derived default".to_owned());
        import_fallback_foreground(is_dark)
    });
    let text = ensure_contrast(raw_fg, editor_bg, 4.5);
    if text != raw_fg {
        warnings.push("editor.foreground contrast adjusted to >= 4.5:1".to_owned());
    }
    let muted = read_color(colors_obj, "descriptionForeground")
        .unwrap_or_else(|| mix(text, editor_bg, 0.35));
    let accent =
        read_color(colors_obj, "focusBorder").unwrap_or_else(|| import_fallback_accent(is_dark));
    let selection = read_color(colors_obj, "editor.selectionBackground")
        .unwrap_or_else(|| mix(accent, editor_bg, if is_dark { 0.35 } else { 0.25 }));
    let popup = read_color(colors_obj, "menu.background")
        .unwrap_or_else(|| mix(editor_bg, if is_dark { Color::WHITE } else { Color::BLACK }, 0.04));

    Ok(CustomThemeImportResult {
        name,
        is_dark,
        palette: ImportedThemePalette {
            frame: sidebar_bg,
            chrome: mix(sidebar_bg, editor_bg, 0.35),
            card: editor_bg,
            popup,
            text,
            muted,
            accent,
            selection,
        },
        warnings,
    })
}

fn read_color(colors: Option<&JsonValue>, key: &str) -> Option<Color> {
    let hex = colors?.get(key)?.as_str()?;
    parse_hex_rgb(hex)
}

fn relative_luminance(c: Color) -> f32 {
    let [pr, pg, pb, a] = c.to_rgba8_premul();
    if a == 0 {
        return 0.0;
    }
    let af = f32::from(a);
    let r = (f32::from(pr) / af).clamp(0.0, 1.0);
    let g = (f32::from(pg) / af).clamp(0.0, 1.0);
    let b = (f32::from(pb) / af).clamp(0.0, 1.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_theme_importer_handles_comments_and_missing_tokens() {
        let jsonc = r##"{
            // Custom developer theme with trailing commas
            "name": "My Ocean",
            "type": "dark",
            "colors": {
                "editor.background": "#181C24",
                "editor.foreground": "#20242C", // intentionally low contrast
            },
        }"##;
        let res = import_custom_theme_jsonc(jsonc)
            .unwrap_or_else(|e| panic!("import failed: {e}"));
        assert_eq!(res.name, "My Ocean");
        assert!(res.is_dark);
        assert!(
            res.warnings
                .iter()
                .any(|w| w.contains("sideBar.background")),
            "expected derived sideBar warning: {:?}",
            res.warnings
        );
        assert!(
            res.warnings
                .iter()
                .any(|w| w.contains("contrast adjusted")),
            "expected contrast adjustment warning: {:?}",
            res.warnings
        );
        assert!(import_custom_theme_jsonc("{ broken").is_err());
    }

    #[test]
    fn imports_three_vscode_theme_fixtures_with_bom_comments_and_selection() {
        let dark_tok = r##"{
            // Real-world dark VS Code theme with tokenColors
            "name": "Nightfall Dark",
            "type": "dark",
            "colors": {
                "editor.background": "#1E1E2E",
                "editor.foreground": "#CDD6F4",
                "sideBar.background": "#181825",
                "editor.selectionBackground": "#45475A",
                "focusBorder": "#89B4FA",
                "menu.background": "#24273A",
            },
            "tokenColors": [
                { "scope": "comment", "settings": { "foreground": "#6C7086" } }
            ]
        }"##;
        let d = import_custom_theme_jsonc(dark_tok).unwrap_or_else(|e| panic!("{e}"));
        assert!(d.is_dark);
        assert!(d.warnings.is_empty());
        assert_eq!(d.palette.selection, Color::from_rgba8_unpremultiplied(0x45, 0x47, 0x5A, 255));

        let light_jsonc = r##"{
            /* Light theme with trailing commas */
            "name": "Daybreak Light",
            "type": "light",
            "colors": {
                "editor.background": "#FFFFFF",
                "editor.foreground": "#24292F",
                "sideBar.background": "#F6F8FA",
                "editor.selectionBackground": "#BBDFFF",
                "focusBorder": "#0969DA",
            },
        }"##;
        let l = import_custom_theme_jsonc(light_jsonc).unwrap_or_else(|e| panic!("{e}"));
        assert!(!l.is_dark);
        assert_eq!(l.name, "Daybreak Light");
        assert!(l.warnings.is_empty());

        let bom_hc = "\u{FEFF}{\"name\":\"HC Neon\",\"type\":\"hcDark\",\"colors\":{\"editor.background\":\"#000000\",\"editor.foreground\":\"#FFFFFF\",\"sideBar.background\":\"#0A0A0A\",\"focusBorder\":\"#00E5FF\"}}";
        let hc = import_custom_theme_jsonc(bom_hc).unwrap_or_else(|e| panic!("BOM rejected: {e}"));
        assert!(hc.is_dark);
        assert_eq!(hc.name, "HC Neon");
        assert_eq!(hc.palette.text, Color::WHITE);
    }
}
