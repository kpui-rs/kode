// @author kongweiguang
#![deny(unsafe_code)]

//! Dependency-free custom Kode JSON theme parser with graceful fallback on malformed input.

use core::fmt;

use kpui::prelude::Color;

use super::kode_themes::{KodePalette, KodeThemeTokens};

/// Structured error returned when a custom theme JSON document cannot be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThemeJsonError {
    message: String,
}

impl ThemeJsonError {
    /// Creates a new custom theme JSON error diagnostic.
    fn new(message: impl Into<String>) -> Self {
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

/// Parses flat custom theme JSON overrides (`"frame": "#1E1F23"`, `"dark": true`, etc.) over `fallback`.
///
/// Rationale: keeping custom theme parsing self-contained avoids adding `serde_json` to `apps/kode`
/// while preserving the active valid palette whenever user JSON contains syntax or color errors.
pub(crate) fn parse_custom_theme_json(
    source: &str,
    fallback: &KodePalette,
) -> Result<KodePalette, ThemeJsonError> {
    let trimmed = source.trim().strip_prefix('\u{feff}').unwrap_or(source.trim());
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(|| ThemeJsonError::new("theme JSON must be an object delimited by braces"))?;
    let mut tokens: KodeThemeTokens = fallback.raw;
    let body = inner.trim();
    if body.is_empty() {
        return Ok(KodePalette::build(tokens));
    }
    for raw_pair in split_top_level_pairs(body)? {
        let pair = raw_pair.trim();
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_val) = pair
            .split_once(':')
            .ok_or_else(|| ThemeJsonError::new(format!("missing ':' in entry '{pair}'")))?;
        let key = parse_quoted(raw_key.trim())?;
        let value = raw_val.trim();
        apply_override(&mut tokens, key, value)?;
    }
    Ok(KodePalette::build(tokens))
}

/// Splits comma-separated JSON key/value entries while respecting quoted strings.
fn split_top_level_pairs(body: &str) -> Result<Vec<&str>, ThemeJsonError> {
    let mut pairs = Vec::new();
    let mut start = 0_usize;
    let mut in_string = false;
    let mut escaped = false;
    for (idx, ch) in body.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            ',' => {
                pairs.push(&body[start..idx]);
                start = idx + 1;
            }
            '{' | '[' | '}' | ']' => {
                return Err(ThemeJsonError::new(
                    "nested objects and arrays are not supported in flat theme JSON",
                ));
            }
            _ => {}
        }
    }
    if in_string {
        return Err(ThemeJsonError::new("unterminated string literal in theme JSON"));
    }
    pairs.push(&body[start..]);
    Ok(pairs)
}

/// Parses a plain double-quoted JSON string token without heap allocation.
fn parse_quoted(token: &str) -> Result<&str, ThemeJsonError> {
    token
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| ThemeJsonError::new(format!("expected quoted string, got '{token}'")))
}

/// Parses `#RRGGBB` or `#RRGGBBAA` hex color literals.
fn parse_hex_color(literal: &str) -> Result<Color, ThemeJsonError> {
    let digits = literal
        .strip_prefix('#')
        .ok_or_else(|| ThemeJsonError::new(format!("color '{literal}' must start with '#'")))?;
    let bytes = digits.as_bytes();
    let (r, g, b, a) = match bytes.len() {
        6 => (
            hex_byte(bytes, 0)?,
            hex_byte(bytes, 2)?,
            hex_byte(bytes, 4)?,
            255,
        ),
        8 => (
            hex_byte(bytes, 0)?,
            hex_byte(bytes, 2)?,
            hex_byte(bytes, 4)?,
            hex_byte(bytes, 6)?,
        ),
        _ => {
            return Err(ThemeJsonError::new(format!(
                "color '{literal}' must use #RRGGBB or #RRGGBBAA"
            )));
        }
    };
    Ok(Color::from_rgba8_unpremultiplied(r, g, b, a))
}

/// Decodes two ASCII hex characters at `start..start+2`.
fn hex_byte(bytes: &[u8], start: usize) -> Result<u8, ThemeJsonError> {
    let hi = hex_nibble(*bytes.get(start).ok_or_else(|| ThemeJsonError::new("short hex"))?)?;
    let lo = hex_nibble(*bytes.get(start + 1).ok_or_else(|| ThemeJsonError::new("short hex"))?)?;
    Ok((hi << 4) | lo)
}

/// Converts a single ASCII hex digit into `0..=15`.
fn hex_nibble(ch: u8) -> Result<u8, ThemeJsonError> {
    match ch {
        b'0'..=b'9' => Ok(ch - b'0'),
        b'a'..=b'f' => Ok(ch - b'a' + 10),
        b'A'..=b'F' => Ok(ch - b'A' + 10),
        _ => Err(ThemeJsonError::new("invalid hexadecimal digit in color")),
    }
}

/// Applies one validated override key into `KodeThemeTokens`.
fn apply_override(tokens: &mut KodeThemeTokens, key: &str, value: &str) -> Result<(), ThemeJsonError> {
    if key == "dark" {
        tokens.dark = match value {
            "true" => true,
            "false" => false,
            _ => return Err(ThemeJsonError::new("'dark' must be a boolean")),
        };
        return Ok(());
    }
    if key == "name" {
        let _ = parse_quoted(value)?;
        return Ok(());
    }
    let hex = parse_quoted(value)?;
    let color = parse_hex_color(hex)?;
    match key {
        "frame" => tokens.frame = color,
        "chrome" => tokens.chrome = color,
        "card" => tokens.card = color,
        "caret_row" => tokens.caret_row = color,
        "popup" => tokens.popup = color,
        "input_bg" => tokens.input_bg = color,
        "border" => tokens.border = color,
        "divider" => tokens.divider = color,
        "selected" => tokens.selected = color,
        "tab_underline" => tokens.tab_underline = color,
        "text" => tokens.text = color,
        "ident" => tokens.ident = color,
        "muted" => tokens.muted = color,
        "dim" => tokens.dim = color,
        "accent" => tokens.accent = color,
        "accent_fill" => tokens.accent_fill = color,
        "error" => tokens.error = color,
        "close_hover" => tokens.close_hover = color,
        "warning" => tokens.warning = color,
        "git.add" => tokens.git_add = color,
        "git.mod" => tokens.git_mod = color,
        "git.del" => tokens.git_del = color,
        "git.conflict" => tokens.git_conflict = color,
        "git.untracked" => tokens.git_untracked = color,
        "syntax.kw" => tokens.syntax.kw = color,
        "syntax.str" => tokens.syntax.str_lit = color,
        "syntax.type" => tokens.syntax.ty = color,
        "syntax.fn" => tokens.syntax.fn_name = color,
        "syntax.num" => tokens.syntax.num = color,
        "syntax.cmt" => tokens.syntax.cmt = color,
        _ => {}
    }
    Ok(())
}
