// @author kongweiguang
#![deny(unsafe_code)]

//! Confined JSONC plugin theme color parser with safe hex decoding and graceful token fallback.
//!
//! Security boundary: file loading canonicalizes both the plugin root and candidate theme file,
//! rejects non-`.json`/`.jsonc` extensions, traversal or symlink escapes, and enforces a strict
//! 1 MiB byte budget. Malformed individual color values emit warnings while keeping sibling valid
//! overrides intact so partial or forward-compatible themes still load safely.

use std::fs;
use std::path::Path;

use crate::workbench::jsonc::{JsonValue, JsoncParser};

use super::discovery::resolve_confined_plugin_path;
use super::types::PluginManifestError;

/// Maximum accepted plugin theme JSONC file size in bytes (1 MiB).
pub const MAX_PLUGIN_THEME_BYTES: usize = 1024 * 1024;

/// Parsed straight sRGB RGBA8 color independent of UI toolkit crates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    /// Constructs an opaque straight sRGB color.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Constructs a straight sRGB color with explicit alpha.
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// Optional semantic palette overrides decoded from a plugin `.json`/`.jsonc` theme file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginThemePaletteOverrides {
    pub name: Option<String>,
    pub base: Option<String>,
    pub dark: Option<bool>,
    pub background: Option<Rgba8>,
    pub surface: Option<Rgba8>,
    pub panel_background: Option<Rgba8>,
    pub sidebar_background: Option<Rgba8>,
    pub editor_background: Option<Rgba8>,
    pub titlebar_background: Option<Rgba8>,
    pub statusbar_background: Option<Rgba8>,
    pub border: Option<Rgba8>,
    pub foreground: Option<Rgba8>,
    pub foreground_muted: Option<Rgba8>,
    pub accent: Option<Rgba8>,
    pub accent_hover: Option<Rgba8>,
    pub selection_background: Option<Rgba8>,
    pub selection_foreground: Option<Rgba8>,
    pub syntax_keyword: Option<Rgba8>,
    pub syntax_string: Option<Rgba8>,
    pub syntax_comment: Option<Rgba8>,
    pub syntax_function: Option<Rgba8>,
    pub syntax_type: Option<Rgba8>,
    pub syntax_number: Option<Rgba8>,
    pub warnings: Vec<String>,
}

/// Parses `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` hexadecimal color literals without panicking.
#[must_use]
pub fn parse_hex_rgba8(raw: &str) -> Option<Rgba8> {
    let digits = raw.trim().strip_prefix('#')?;
    let bytes = digits.as_bytes();
    match bytes.len() {
        3 => Some(Rgba8::rgb(
            hex_nibble(bytes[0])? * 17,
            hex_nibble(bytes[1])? * 17,
            hex_nibble(bytes[2])? * 17,
        )),
        4 => Some(Rgba8::rgba(
            hex_nibble(bytes[0])? * 17,
            hex_nibble(bytes[1])? * 17,
            hex_nibble(bytes[2])? * 17,
            hex_nibble(bytes[3])? * 17,
        )),
        6 => Some(Rgba8::rgb(
            hex_byte(bytes, 0)?,
            hex_byte(bytes, 2)?,
            hex_byte(bytes, 4)?,
        )),
        8 => Some(Rgba8::rgba(
            hex_byte(bytes, 0)?,
            hex_byte(bytes, 2)?,
            hex_byte(bytes, 4)?,
            hex_byte(bytes, 6)?,
        )),
        _ => None,
    }
}

/// Parses a plugin theme JSONC string into semantic overrides, ignoring unknown keys safely.
///
/// Accepts semantic color tokens either at top level or nested inside `"colors": { ... }`, as
/// well as syntax tokens inside `"colors": { "syntax": { ... } }`. Malformed individual color
/// entries record recoverable warnings instead of aborting valid sibling overrides.
pub fn parse_plugin_theme_jsonc(
    source: &str,
) -> Result<PluginThemePaletteOverrides, PluginManifestError> {
    let decoded = crate::decode_text_input(source).trim();
    if decoded.len() > MAX_PLUGIN_THEME_BYTES {
        return Err(PluginManifestError::SizeLimitExceeded {
            bytes: decoded.len(),
            limit: MAX_PLUGIN_THEME_BYTES,
        });
    }
    let root = JsoncParser
        .parse(decoded)
        .map_err(|err| PluginManifestError::ParseError(format!("theme JSONC parse failed: {err}")))?;
    let Some(obj) = root.as_object() else {
        return Err(PluginManifestError::ParseError(
            "theme JSONC root must be an object".to_owned(),
        ));
    };

    let mut out = PluginThemePaletteOverrides::default();
    if let Some(raw_name) = obj.get("name") {
        match raw_name.as_str() {
            Some(text) if !text.trim().is_empty() => out.name = Some(text.trim().to_owned()),
            Some(_) => {}
            None => out.warnings.push("'name' must be a string; ignored".to_owned()),
        }
    }
    if let Some(raw_base) = obj.get("base") {
        match raw_base.as_str() {
            Some(text) if !text.trim().is_empty() => out.base = Some(text.trim().to_owned()),
            Some(_) => {}
            None => out.warnings.push("'base' must be a string; ignored".to_owned()),
        }
    }
    if let Some(raw_dark) = obj.get("dark") {
        match raw_dark.as_bool() {
            Some(flag) => out.dark = Some(flag),
            None => out.warnings.push("'dark' must be a boolean; ignored".to_owned()),
        }
    }

    // Apply nested `colors` overrides first so explicit top-level overrides behave consistently.
    if let Some(colors_val) = obj.get("colors") {
        apply_colors_map(colors_val, &mut out);
    }
    for (key, value) in obj {
        if matches!(key.as_str(), "name" | "base" | "dark" | "include" | "colors") {
            continue;
        }
        apply_semantic_entry(key, value, &mut out);
    }
    Ok(out)
}

/// Loads and parses a plugin theme JSONC file strictly confined inside `plugin_root`.
pub fn parse_plugin_theme_file_confined(
    plugin_root: &Path,
    relative_path: &str,
) -> Result<PluginThemePaletteOverrides, PluginManifestError> {
    let resolved = resolve_confined_plugin_path(plugin_root, relative_path)?;
    let has_valid_ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("jsonc"));
    if !has_valid_ext {
        return Err(PluginManifestError::InvalidPath(format!(
            "plugin theme must use .json or .jsonc extension: {relative_path}"
        )));
    }
    let meta = fs::metadata(&resolved).map_err(|err| PluginManifestError::Io(err.to_string()))?;
    if meta.len() > MAX_PLUGIN_THEME_BYTES as u64 {
        return Err(PluginManifestError::SizeLimitExceeded {
            bytes: meta.len() as usize,
            limit: MAX_PLUGIN_THEME_BYTES,
        });
    }
    let content =
        fs::read_to_string(&resolved).map_err(|err| PluginManifestError::Io(err.to_string()))?;
    parse_plugin_theme_jsonc(&content)
}

fn apply_colors_map(colors_val: &JsonValue, out: &mut PluginThemePaletteOverrides) {
    let Some(colors) = colors_val.as_object() else {
        out.warnings
            .push("'colors' must be an object; ignored".to_owned());
        return;
    };
    for (key, value) in colors {
        match key.as_str() {
            "syntax" => apply_syntax_map(value, out),
            "gutter" | "git" | "lanes" | "ansi" => {}
            _ => apply_semantic_entry(key, value, out),
        }
    }
}

fn apply_syntax_map(syntax_val: &JsonValue, out: &mut PluginThemePaletteOverrides) {
    let Some(syntax) = syntax_val.as_object() else {
        out.warnings
            .push("'colors.syntax' must be an object; ignored".to_owned());
        return;
    };
    for (key, value) in syntax {
        let target = match key.as_str() {
            "kw" | "keyword" => &mut out.syntax_keyword,
            "str" | "string" => &mut out.syntax_string,
            "cmt" | "comment" => &mut out.syntax_comment,
            "fn" | "function" => &mut out.syntax_function,
            "type" => &mut out.syntax_type,
            "num" | "number" => &mut out.syntax_number,
            _ => continue,
        };
        if let Some(color) = decode_color_warn(value, &format!("colors.syntax.{key}"), &mut out.warnings) {
            *target = Some(color);
        }
    }
}

fn apply_semantic_entry(key: &str, value: &JsonValue, out: &mut PluginThemePaletteOverrides) {
    let target = match key {
        "background" | "frame" => &mut out.background,
        "surface" | "chrome" => &mut out.surface,
        "panel_background" => &mut out.panel_background,
        "sidebar_background" => &mut out.sidebar_background,
        "editor_background" | "card" => &mut out.editor_background,
        "titlebar_background" => &mut out.titlebar_background,
        "statusbar_background" => &mut out.statusbar_background,
        "border" => &mut out.border,
        "foreground" | "text" => &mut out.foreground,
        "foreground_muted" | "muted" => &mut out.foreground_muted,
        "accent" => &mut out.accent,
        "accent_hover" => &mut out.accent_hover,
        "selection_background" | "selected" => &mut out.selection_background,
        "selection_foreground" | "ident" => &mut out.selection_foreground,
        "syntax_keyword" | "syntax.kw" | "syntax.keyword" => &mut out.syntax_keyword,
        "syntax_string" | "syntax.str" | "syntax.string" => &mut out.syntax_string,
        "syntax_comment" | "syntax.cmt" | "syntax.comment" => &mut out.syntax_comment,
        "syntax_function" | "syntax.fn" | "syntax.function" => &mut out.syntax_function,
        "syntax_type" | "syntax.type" => &mut out.syntax_type,
        "syntax_number" | "syntax.num" | "syntax.number" => &mut out.syntax_number,
        _ => return,
    };
    if let Some(color) = decode_color_warn(value, key, &mut out.warnings) {
        *target = Some(color);
    }
}

fn decode_color_warn(value: &JsonValue, key: &str, warnings: &mut Vec<String>) -> Option<Rgba8> {
    let Some(raw) = value.as_str() else {
        warnings.push(format!("'{key}' must be a hex color string; ignored"));
        return None;
    };
    let parsed = parse_hex_rgba8(raw);
    if parsed.is_none() {
        warnings.push(format!("'{key}' has invalid hex color '{raw}'; ignored"));
    }
    parsed
}

fn hex_byte(bytes: &[u8], start: usize) -> Option<u8> {
    let hi = hex_nibble(*bytes.get(start)?)?;
    let lo = hex_nibble(*bytes.get(start + 1)?)?;
    Some((hi << 4) | lo)
}

fn hex_nibble(ch: u8) -> Option<u8> {
    match ch {
        b'0'..=b'9' => Some(ch - b'0'),
        b'a'..=b'f' => Some(ch - b'a' + 10),
        b'A'..=b'F' => Some(ch - b'A' + 10),
        _ => None,
    }
}
