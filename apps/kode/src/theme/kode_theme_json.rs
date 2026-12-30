// @author kongweiguang
#![deny(unsafe_code)]

//! Grouped JSONC custom Kode theme parser reusing `kode_core::workbench::JsoncParser`.
//!
//! Supports comments, trailing commas, `name`/`base`/`dark`, grouped `colors.{gutter,git,syntax,
//! lanes,ansi}`, and backward-compatible flat key overrides while preserving the active palette on
//! malformed input.

use core::fmt;

use kode_core::workbench::{JsonValue, JsoncParser};
use kpui::prelude::Color;

use super::kode_themes::{
    KodePalette, KodeThemeId, KodeThemeTokens, SemanticSurfaceOverrides,
};

/// Structured error returned when a custom theme JSONC document cannot be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThemeJsonError {
    message: String,
}

impl ThemeJsonError {
    /// Creates a new custom theme JSONC error diagnostic.
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ThemeJsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ThemeJsonError {}

/// Parsed custom theme metadata, derived palette, and recoverable field warnings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedTheme {
    pub(crate) name: Option<String>,
    pub(crate) palette: KodePalette,
    pub(crate) warnings: Vec<String>,
}

/// Parses a custom JSONC theme document over `fallback` (supports grouped and flat forms).
pub(crate) fn parse_custom_theme_json(
    source: &str,
    fallback: &KodePalette,
) -> Result<KodePalette, ThemeJsonError> {
    parse_custom_theme_jsonc(source, fallback).map(|parsed| parsed.palette)
}

/// Parses a custom JSONC theme document and returns optional `name` plus recoverable warnings.
pub(crate) fn parse_custom_theme_jsonc(
    source: &str,
    fallback: &KodePalette,
) -> Result<ParsedTheme, ThemeJsonError> {
    let trimmed = kode_core::decode_text_input(source).trim();
    let root = JsoncParser
        .parse(trimmed)
        .map_err(|err| ThemeJsonError::new(format!("theme JSONC parse failed: {err}")))?; // I18N-ALLOW: internal theme JSONC parse diagnostic
    let object = root
        .as_object()
        .ok_or_else(|| ThemeJsonError::new("theme JSONC root must be an object"))?;

    let mut warnings = Vec::new();
    let mut name = None;
    let mut surfaces = SemanticSurfaceOverrides::default();
    let mut tokens = resolve_base_tokens(object.get("base"), fallback, &mut warnings);

    if let Some(raw_name) = object.get("name") {
        match raw_name.as_str() {
            Some(text) => name = Some(text.to_owned()),
            None => warnings.push("'name' must be a string; ignored".to_owned()),
        }
    }
    if let Some(raw_dark) = object.get("dark") {
        match raw_dark.as_bool() {
            Some(flag) => tokens.dark = flag,
            None => return Err(ThemeJsonError::new("'dark' must be a boolean")),
        }
    }

    // Apply grouped `colors` object when present.
    if let Some(colors_val) = object.get("colors") {
        apply_colors_object(colors_val, &mut tokens, &mut surfaces, &mut warnings, false)?;
    }

    // Preserve backward compatibility with flat top-level color overrides (`"frame": "#1E1F23"`).
    for (key, value) in object {
        if matches!(key.as_str(), "name" | "base" | "dark" | "include" | "colors") {
            continue;
        }
        let hex = value
            .as_str()
            .ok_or_else(|| ThemeJsonError::new(format!("expected hex color string for '{key}'")))?;
        let color = parse_hex_color(hex)?;
        apply_flat_or_core_color(&mut tokens, &mut surfaces, key, color, &mut warnings);
    }

    Ok(ParsedTheme {
        name,
        palette: KodePalette::build(tokens).with_surfaces(surfaces),
        warnings,
    })
}

/// Applies an overlay `JsonValue` onto an existing `KodeThemeTokens` during `include` resolution.
pub(crate) fn apply_theme_value_layer(
    root: &JsonValue,
    tokens: &mut KodeThemeTokens,
    surfaces: &mut SemanticSurfaceOverrides,
    name: &mut Option<String>,
    warnings: &mut Vec<String>,
    graceful: bool,
) -> Result<(), ThemeJsonError> {
    let object = root
        .as_object()
        .ok_or_else(|| ThemeJsonError::new("included theme JSONC root must be an object"))?;
    let explicit_base = object.get("base").and_then(JsonValue::as_str);
    if let Some(base) = explicit_base
        && let Some(preset) = KodeThemeId::from_id(base)
    {
        *tokens = preset.tokens();
        *surfaces = SemanticSurfaceOverrides::default();
    } else if graceful
        && explicit_base.is_none()
        && let Some(flag) = object.get("dark").and_then(JsonValue::as_bool)
        && flag != tokens.dark
    {
        // Plugin themes declaring only `"dark": false/true` inherit matching base polarity.
        let preset = if flag {
            KodeThemeId::KodeDark
        } else {
            KodeThemeId::KodeLight
        };
        *tokens = preset.tokens();
        *surfaces = SemanticSurfaceOverrides::default();
    }
    if let Some(text) = object.get("name").and_then(JsonValue::as_str) {
        *name = Some(text.to_owned());
    }
    if let Some(flag) = object.get("dark").and_then(JsonValue::as_bool) {
        tokens.dark = flag;
    }
    if let Some(colors_val) = object.get("colors") {
        apply_colors_object(colors_val, tokens, surfaces, warnings, graceful)?;
    }
    for (key, value) in object {
        if matches!(key.as_str(), "name" | "base" | "dark" | "include" | "colors") {
            continue;
        }
        if let Some(hex) = value.as_str() {
            match parse_hex_color(hex) {
                Ok(color) => apply_flat_or_core_color(tokens, surfaces, key, color, warnings),
                Err(err) if graceful => warnings.push(format!("'{key}': {err}; ignored")),
                Err(err) => return Err(err),
            }
        } else if !graceful {
            warnings.push(format!("ignored non-string override '{key}'"));
        }
    }
    Ok(())
}

fn resolve_base_tokens(
    base_val: Option<&JsonValue>,
    fallback: &KodePalette,
    warnings: &mut Vec<String>,
) -> KodeThemeTokens {
    let Some(val) = base_val else {
        return fallback.raw;
    };
    let Some(id) = val.as_str() else {
        warnings.push("'base' must be a string; keeping active palette".to_owned());
        return fallback.raw;
    };
    if let Some(preset) = KodeThemeId::from_id(id) {
        preset.tokens()
    } else {
        warnings.push(format!("unknown base theme '{id}'; keeping active palette"));
        fallback.raw
    }
}

fn apply_colors_object(
    colors_val: &JsonValue,
    tokens: &mut KodeThemeTokens,
    surfaces: &mut SemanticSurfaceOverrides,
    warnings: &mut Vec<String>,
    graceful: bool,
) -> Result<(), ThemeJsonError> {
    let Some(colors) = colors_val.as_object() else {
        if graceful {
            warnings.push("'colors' must be an object; ignored".to_owned());
            return Ok(());
        }
        return Err(ThemeJsonError::new("'colors' must be an object"));
    };
    for (key, value) in colors {
        match key.as_str() {
            "gutter" => apply_gutter_group(value, tokens, warnings),
            "git" => apply_git_group(value, tokens, warnings),
            "syntax" => apply_syntax_group(value, tokens, warnings),
            "lanes" => apply_color_array(value, &mut tokens.lanes, "colors.lanes", warnings),
            "ansi" => apply_color_array(value, &mut tokens.ansi, "colors.ansi", warnings),
            _ => {
                if let Some(hex) = value.as_str() {
                    match parse_hex_color(hex) {
                        Ok(color) => {
                            apply_flat_or_core_color(tokens, surfaces, key, color, warnings);
                        }
                        Err(err) if graceful => {
                            warnings.push(format!("'colors.{key}': {err}; ignored"));
                        }
                        Err(err) => return Err(err),
                    }
                } else {
                    warnings.push(format!("expected hex string for 'colors.{key}'; ignored"));
                }
            }
        }
    }
    Ok(())
}

fn apply_gutter_group(value: &JsonValue, tokens: &mut KodeThemeTokens, warnings: &mut Vec<String>) {
    let Some(obj) = value.as_object() else {
        warnings.push("'colors.gutter' must be an object; ignored".to_owned());
        return;
    };
    for (k, v) in obj {
        let Some(color) = read_hex_warn(v, &format!("colors.gutter.{k}"), warnings) else {
            continue;
        };
        match k.as_str() {
            "idle" | "normal" => tokens.gutter_idle = color,
            "current" => tokens.gutter_cur = color,
            _ => warnings.push(format!("unknown key 'colors.gutter.{k}'; ignored")),
        }
    }
}

fn apply_git_group(value: &JsonValue, tokens: &mut KodeThemeTokens, warnings: &mut Vec<String>) {
    let Some(obj) = value.as_object() else {
        warnings.push("'colors.git' must be an object; ignored".to_owned());
        return;
    };
    for (k, v) in obj {
        let Some(color) = read_hex_warn(v, &format!("colors.git.{k}"), warnings) else {
            continue;
        };
        match k.as_str() {
            "add" | "added" => tokens.git_add = color,
            "add_bright" => tokens.git_add_bright = color,
            "mod" | "modified" => tokens.git_mod = color,
            "rename" | "renamed" => tokens.git_rename = color,
            "del" | "deleted" => tokens.git_del = color,
            "conflict" => tokens.git_conflict = color,
            "merged" => tokens.git_merged = color,
            "untracked" => tokens.git_untracked = color,
            _ => warnings.push(format!("unknown key 'colors.git.{k}'; ignored")),
        }
    }
}

fn apply_syntax_group(value: &JsonValue, tokens: &mut KodeThemeTokens, warnings: &mut Vec<String>) {
    let Some(obj) = value.as_object() else {
        warnings.push("'colors.syntax' must be an object; ignored".to_owned());
        return;
    };
    for (k, v) in obj {
        let Some(color) = read_hex_warn(v, &format!("colors.syntax.{k}"), warnings) else {
            continue;
        };
        match k.as_str() {
            "kw" | "keyword" => tokens.syntax.kw = color,
            "str" | "string" => tokens.syntax.str_lit = color,
            "type" => tokens.syntax.ty = color,
            "field" | "property" => tokens.syntax.field = color,
            "iface" | "interface" => tokens.syntax.iface = color,
            "fn" | "function" => tokens.syntax.fn_name = color,
            "num" | "number" => tokens.syntax.num = color,
            "const" | "constant" => tokens.syntax.const_val = color,
            "attr" | "attribute" => tokens.syntax.attr = color,
            "builtin" => tokens.syntax.builtin = color,
            "macro" => tokens.syntax.macro_name = color,
            "cmt" | "comment" => tokens.syntax.cmt = color,
            _ => warnings.push(format!("unknown key 'colors.syntax.{k}'; ignored")),
        }
    }
}

fn apply_color_array<const N: usize>(
    value: &JsonValue,
    target: &mut [Color; N],
    label: &str,
    warnings: &mut Vec<String>,
) {
    let Some(items) = value.as_array() else {
        warnings.push(format!("'{label}' must be an array; ignored"));
        return;
    };
    if items.len() != N {
        warnings.push(format!("'{label}' expected {N} colors, got {}", items.len())); // I18N-ALLOW: internal theme JSONC parse diagnostic
    }
    for (idx, item) in items.iter().take(N).enumerate() {
        if let Some(color) = read_hex_warn(item, &format!("{label}[{idx}]"), warnings) {
            target[idx] = color;
        }
    }
}

fn read_hex_warn(value: &JsonValue, key: &str, warnings: &mut Vec<String>) -> Option<Color> {
    let Some(raw) = value.as_str() else {
        warnings.push(format!("'{key}' must be a hex string; ignored"));
        return None;
    };
    match parse_hex_color(raw) {
        Ok(color) => Some(color),
        Err(err) => {
            warnings.push(format!("'{key}': {err}"));
            None
        }
    }
}

/// Parses `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` hex color literals using `kode_core`.
pub(crate) fn parse_hex_color(literal: &str) -> Result<Color, ThemeJsonError> {
    let parsed = kode_core::plugins::parse_hex_rgba8(literal).ok_or_else(|| {
        ThemeJsonError::new(format!(
            "color '{literal}' must use #RGB, #RGBA, #RRGGBB, or #RRGGBBAA" // I18N-ALLOW: internal theme JSONC parse diagnostic
        ))
    })?;
    Ok(Color::from_rgba8_unpremultiplied(
        parsed.r, parsed.g, parsed.b, parsed.a,
    ))
}

fn apply_flat_or_core_color(
    tokens: &mut KodeThemeTokens,
    surfaces: &mut SemanticSurfaceOverrides,
    key: &str,
    color: Color,
    warnings: &mut Vec<String>,
) {
    match key {
        "frame" | "background" => tokens.frame = color,
        "chrome" => tokens.chrome = color,
        "surface" => {
            tokens.chrome = color;
            tokens.popup = color;
        }
        "panel_background" => surfaces.panel_bg = Some(color),
        "sidebar_background" => {
            tokens.chrome = color;
            surfaces.sidebar_bg = Some(color);
        }
        "editor_background" | "card" => {
            tokens.card = color;
            surfaces.editor_bg = Some(color);
        }
        "titlebar_background" => surfaces.titlebar_bg = Some(color),
        "statusbar_background" => surfaces.statusbar_bg = Some(color),
        "caret_row" => tokens.caret_row = color,
        "popup" => tokens.popup = color,
        "input_bg" => tokens.input_bg = color,
        "border" => tokens.border = color,
        "divider" => tokens.divider = color,
        "selected" | "selection_background" => tokens.selected = color,
        "tab_underline" => tokens.tab_underline = color,
        "text" | "foreground" => tokens.text = color,
        "ident" | "selection_foreground" => tokens.ident = color,
        "muted" | "foreground_muted" => tokens.muted = color,
        "dim" => tokens.dim = color,
        "accent" => {
            tokens.accent = color;
            tokens.accent_fill = color;
            tokens.tab_underline = color;
        }
        "accent_hover" => surfaces.accent_hover = Some(color),
        "accent_fill" => tokens.accent_fill = color,
        "error" => tokens.error = color,
        "close_hover" => tokens.close_hover = color,
        "warning" => tokens.warning = color,
        "git.add" => tokens.git_add = color,
        "git.mod" => tokens.git_mod = color,
        "git.del" => tokens.git_del = color,
        "git.conflict" => tokens.git_conflict = color,
        "git.untracked" => tokens.git_untracked = color,
        "syntax.kw" | "syntax_keyword" | "syntax.keyword" => tokens.syntax.kw = color,
        "syntax.str" | "syntax_string" | "syntax.string" => tokens.syntax.str_lit = color,
        "syntax.type" | "syntax_type" => tokens.syntax.ty = color,
        "syntax.fn" | "syntax_function" | "syntax.function" => tokens.syntax.fn_name = color,
        "syntax.num" | "syntax_number" | "syntax.number" => tokens.syntax.num = color,
        "syntax.cmt" | "syntax_comment" | "syntax.comment" => tokens.syntax.cmt = color,
        _ => warnings.push(format!("unknown theme color key '{key}'; ignored")),
    }
}
