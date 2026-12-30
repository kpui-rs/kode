// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for confined plugin theme `.jsonc` parsing and hex color validation.

use std::fs;
use std::path::PathBuf;

use super::theme_colors::{
    MAX_PLUGIN_THEME_BYTES, Rgba8, parse_hex_rgba8, parse_plugin_theme_file_confined,
    parse_plugin_theme_jsonc,
};
use super::types::PluginManifestError;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-theme-col-{tag}-{}-{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn hex_parser_supports_rgb_rgba_rrggbb_and_rrggbbaa_safely() {
    assert_eq!(parse_hex_rgba8("#abc"), Some(Rgba8::rgb(0xAA, 0xBB, 0xCC)));
    assert_eq!(parse_hex_rgba8("#1234"), Some(Rgba8::rgba(0x11, 0x22, 0x33, 0x44)));
    assert_eq!(parse_hex_rgba8("#10b981"), Some(Rgba8::rgb(0x10, 0xB9, 0x81)));
    assert_eq!(parse_hex_rgba8(" #F59E0B80 "), Some(Rgba8::rgba(0xF5, 0x9E, 0x0B, 0x80)));
    for bad in ["", "#", "10b981", "#12", "#12345", "#1234567", "#123456789", "#GGGGGG", "#12ZZ56"] {
        assert_eq!(parse_hex_rgba8(bad), None, "expected malformed hex `{bad}` to return None");
    }
}

#[test]
fn jsonc_theme_parses_all_semantic_tokens_comments_and_ignores_unknown_keys() {
    let raw = r##"{
      // Emerald dark custom theme with trailing commas and unknown metadata.
      "name": "Emerald Nocturne",
      "base": "kode-dark",
      "dark": true,
      "unknown_meta": { "nested": 123 },
      "colors": {
        "background": "#0B1614",
        "surface": "#10201C",
        "panel_background": "#122621",
        "sidebar_background": "#0E1D19",
        "editor_background": "#0A1412",
        "titlebar_background": "#081210",
        "statusbar_background": "#091815",
        "border": "#1E3A33",
        "foreground": "#E6F4F1",
        "foreground_muted": "#8AB0A7",
        "accent": "#10B981",
        "accent_hover": "#34D399CC",
        "selection_background": "#1B4D3E",
        "selection_foreground": "#F0FDF4",
        "syntax_keyword": "#F59E0B",
        "syntax_string": "#6EE7B7",
        "syntax_comment": "#6B8E85",
        "syntax_function": "#38BDF8",
        "syntax_type": "#C084FC",
        "syntax_number": "#FB7185",
        "totally_unknown_color": "#ABCDEF",
      },
    }"##;

    let parsed = parse_plugin_theme_jsonc(raw).unwrap_or_else(|e| panic!("parse failed: {e}"));
    assert!(parsed.warnings.is_empty(), "unexpected warnings: {:?}", parsed.warnings);
    assert_eq!(parsed.name.as_deref(), Some("Emerald Nocturne"));
    assert_eq!(parsed.base.as_deref(), Some("kode-dark"));
    assert_eq!(parsed.dark, Some(true));
    assert_eq!(parsed.background, Some(Rgba8::rgb(0x0B, 0x16, 0x14)));
    assert_eq!(parsed.surface, Some(Rgba8::rgb(0x10, 0x20, 0x1C)));
    assert_eq!(parsed.panel_background, Some(Rgba8::rgb(0x12, 0x26, 0x21)));
    assert_eq!(parsed.sidebar_background, Some(Rgba8::rgb(0x0E, 0x1D, 0x19)));
    assert_eq!(parsed.editor_background, Some(Rgba8::rgb(0x0A, 0x14, 0x12)));
    assert_eq!(parsed.titlebar_background, Some(Rgba8::rgb(0x08, 0x12, 0x10)));
    assert_eq!(parsed.statusbar_background, Some(Rgba8::rgb(0x09, 0x18, 0x15)));
    assert_eq!(parsed.border, Some(Rgba8::rgb(0x1E, 0x3A, 0x33)));
    assert_eq!(parsed.foreground, Some(Rgba8::rgb(0xE6, 0xF4, 0xF1)));
    assert_eq!(parsed.foreground_muted, Some(Rgba8::rgb(0x8A, 0xB0, 0xA7)));
    assert_eq!(parsed.accent, Some(Rgba8::rgb(0x10, 0xB9, 0x81)));
    assert_eq!(parsed.accent_hover, Some(Rgba8::rgba(0x34, 0xD3, 0x99, 0xCC)));
    assert_eq!(parsed.selection_background, Some(Rgba8::rgb(0x1B, 0x4D, 0x3E)));
    assert_eq!(parsed.selection_foreground, Some(Rgba8::rgb(0xF0, 0xFD, 0xF4)));
    assert_eq!(parsed.syntax_keyword, Some(Rgba8::rgb(0xF5, 0x9E, 0x0B)));
    assert_eq!(parsed.syntax_string, Some(Rgba8::rgb(0x6E, 0xE7, 0xB7)));
    assert_eq!(parsed.syntax_comment, Some(Rgba8::rgb(0x6B, 0x8E, 0x85)));
    assert_eq!(parsed.syntax_function, Some(Rgba8::rgb(0x38, 0xBD, 0xF8)));
    assert_eq!(parsed.syntax_type, Some(Rgba8::rgb(0xC0, 0x84, 0xFC)));
    assert_eq!(parsed.syntax_number, Some(Rgba8::rgb(0xFB, 0x71, 0x85)));
}

#[test]
fn malformed_hex_and_bad_types_warn_gracefully_without_dropping_valid_tokens() {
    let raw = r##"{
      "name": 42,
      "dark": "yes",
      "colors": {
        "editor_background": "#101820",
        "accent": "not-a-color",
        "border": 999,
        "syntax": {
          "keyword": "#F59E0B",
          "string": "#ZZZZZZ",
        },
      },
      "foreground": "#ECEFF4",
    }"##;

    let parsed = parse_plugin_theme_jsonc(raw).unwrap_or_else(|e| panic!("should recover: {e}"));
    assert_eq!(parsed.editor_background, Some(Rgba8::rgb(0x10, 0x18, 0x20)));
    assert_eq!(parsed.foreground, Some(Rgba8::rgb(0xEC, 0xEF, 0xF4)));
    assert_eq!(parsed.syntax_keyword, Some(Rgba8::rgb(0xF5, 0x9E, 0x0B)));
    assert_eq!(parsed.accent, None);
    assert_eq!(parsed.border, None);
    assert_eq!(parsed.syntax_string, None);
    assert_eq!(parsed.warnings.len(), 5, "warnings: {:?}", parsed.warnings);
}

#[test]
fn confined_theme_loader_rejects_traversal_bad_extension_and_oversized_files() {
    let root = temp_dir("confined");
    let plugin_root = root.join("plug");
    let themes_dir = plugin_root.join("themes");
    fs::create_dir_all(&themes_dir).unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join("secret.jsonc"), r##"{ "accent": "#112233" }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(themes_dir.join("note.txt"), r##"{ "accent": "#112233" }"##)
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        themes_dir.join("huge.jsonc"),
        format!("{{ \"name\": \"H\"{}}}", " ".repeat(MAX_PLUGIN_THEME_BYTES + 16)),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    fs::write(
        themes_dir.join("ok.jsonc"),
        r##"{ "editor_background": "#0F1F1B", "accent": "#10B981" }"##,
    )
    .unwrap_or_else(|e| panic!("{e}"));

    assert!(matches!(
        parse_plugin_theme_file_confined(&plugin_root, "../secret.jsonc"),
        Err(PluginManifestError::InvalidPath(_))
    ));
    assert!(matches!(
        parse_plugin_theme_file_confined(&plugin_root, "themes/note.txt"),
        Err(PluginManifestError::InvalidPath(_))
    ));
    assert!(matches!(
        parse_plugin_theme_file_confined(&plugin_root, "themes/huge.jsonc"),
        Err(PluginManifestError::SizeLimitExceeded { .. })
    ));

    let ok = parse_plugin_theme_file_confined(&plugin_root, "themes/ok.jsonc")
        .unwrap_or_else(|e| panic!("expected ok: {e}"));
    assert_eq!(ok.editor_background, Some(Rgba8::rgb(0x0F, 0x1F, 0x1B)));
    assert_eq!(ok.accent, Some(Rgba8::rgb(0x10, 0xB9, 0x81)));
    let _ = fs::remove_dir_all(&root);
}
