// @author kongweiguang
#![deny(unsafe_code)]

//! Inline color literal scanner (`#RGB/#RRGGBB/#RRGGBBAA/rgb/hsl/oklch`) and lossless picker state.

use std::ops::Range;

use super::tokens::{MAX_MINIFIED_LINE_CHARS, OklchColor, RgbColor, oklch_to_srgb, srgb_to_oklch};

/// Supported inline CSS/design color literal serialization formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorFormat {
    Hex,
    Rgb,
    Hsl,
    Oklch,
}

/// Straight floating-point RGBA color with channels normalized to `0.0..=1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RgbaF32 {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl RgbaF32 {
    /// Constructs a clamped RGBA color.
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self {
            r: r.clamp(0.0, 1.0),
            g: g.clamp(0.0, 1.0),
            b: b.clamp(0.0, 1.0),
            a: a.clamp(0.0, 1.0),
        }
    }

    /// Converts 8-bit straight RGBA channels to normalized floats.
    #[must_use]
    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self::new(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            f32::from(a) / 255.0,
        )
    }

    /// Converts normalized channels to 8-bit straight RGBA.
    #[must_use]
    pub fn to_rgba8(self) -> [u8; 4] {
        [
            to_u8(self.r),
            to_u8(self.g),
            to_u8(self.b),
            to_u8(self.a),
        ]
    }
}

/// One detected inline color literal and its exact UTF-8 byte range inside a line.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorLiteral {
    pub byte_range: Range<usize>,
    pub color: RgbaF32,
    pub format: ColorFormat,
}

/// Interactive color-picker binding targeting one inline literal span.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerState {
    pub open: bool,
    pub line: u64,
    pub byte_range: Range<usize>,
    pub color: RgbaF32,
    pub format: ColorFormat,
}

impl ColorPickerState {
    /// Opens a picker anchored to a detected literal on `line`.
    #[must_use]
    pub fn open_for(line: u64, literal: &ColorLiteral) -> Self {
        Self {
            open: true,
            line,
            byte_range: literal.byte_range.clone(),
            color: literal.color,
            format: literal.format,
        }
    }

    /// Closes the picker popover without modifying the source line.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Updates the picker color value.
    pub fn set_color(&mut self, color: RgbaF32) {
        self.color = color;
    }

    /// Switches output serialization format (`HEX`, `RGB`, `HSL`, or `OKLCH`).
    pub fn set_format(&mut self, format: ColorFormat) {
        self.format = format;
    }

    /// Formats the current color in the active serialization format.
    #[must_use]
    pub fn formatted_value(&self) -> String {
        format_color(self.color, self.format)
    }

    /// Splices the formatted color into `line`, preserving surrounding quotes and punctuation.
    ///
    /// Returns the updated line and the new caret offset placed immediately after the literal.
    #[must_use]
    pub fn apply_to_line(&mut self, line: &str) -> Option<(String, usize)> {
        if self.byte_range.start > self.byte_range.end || self.byte_range.end > line.len() {
            return None;
        }
        if !line.is_char_boundary(self.byte_range.start)
            || !line.is_char_boundary(self.byte_range.end)
        {
            return None;
        }
        let replacement = self.formatted_value();
        let mut out = String::with_capacity(
            line.len()
                .saturating_sub(self.byte_range.len())
                .saturating_add(replacement.len()),
        );
        out.push_str(&line[..self.byte_range.start]);
        out.push_str(&replacement);
        let new_end = self.byte_range.start.saturating_add(replacement.len());
        out.push_str(&line[self.byte_range.end..]);
        self.byte_range = self.byte_range.start..new_end;
        Some((out, new_end))
    }
}

/// Scans `line` for inline color literals, degrading to empty on lines over `10,000` chars.
#[must_use]
pub fn detect_color_literals(line: &str) -> Vec<ColorLiteral> {
    if line.len() > MAX_MINIFIED_LINE_CHARS.saturating_mul(4)
        || line.chars().count() > MAX_MINIFIED_LINE_CHARS
    {
        return Vec::new();
    }
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut idx = 0_usize;
    while idx < bytes.len() {
        let prev_is_ident = idx > 0 && is_ident_char(bytes[idx - 1]);
        if !prev_is_ident && bytes[idx] == b'#' {
            if let Some((len, color)) = parse_hex_literal(&bytes[idx..]) {
                out.push(ColorLiteral {
                    byte_range: idx..(idx + len),
                    color,
                    format: ColorFormat::Hex,
                });
                idx += len;
                continue;
            }
        } else if !prev_is_ident
            && bytes[idx].is_ascii_alphabetic()
            && let Some((len, color, format)) = parse_func_literal(line, idx)
        {
            out.push(ColorLiteral {
                byte_range: idx..(idx + len),
                color,
                format,
            });
            idx += len;
            continue;
        }
        idx += 1;
    }
    out
}

/// Formats `color` losslessly in the requested `ColorFormat`.
#[must_use]
pub fn format_color(color: RgbaF32, format: ColorFormat) -> String {
    let [r, g, b, a] = color.to_rgba8();
    match format {
        ColorFormat::Hex => {
            if a == 255 {
                format!("#{r:02X}{g:02X}{b:02X}")
            } else {
                format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
            }
        }
        ColorFormat::Rgb => {
            if a == 255 {
                format!("rgb({r}, {g}, {b})")
            } else {
                format!("rgba({r}, {g}, {b}, {:.2})", color.a)
            }
        }
        ColorFormat::Hsl => {
            let (h, s, l) = rgb_to_hsl(color.r, color.g, color.b);
            if a == 255 {
                format!("hsl({h:.0}, {:.0}%, {:.0}%)", s * 100.0, l * 100.0)
            } else {
                format!(
                    "hsla({h:.0}, {:.0}%, {:.0}%, {:.2})",
                    s * 100.0,
                    l * 100.0,
                    color.a
                )
            }
        }
        ColorFormat::Oklch => {
            let lch = srgb_to_oklch(RgbColor::new(r, g, b));
            if a == 255 {
                format!("oklch({:.3} {:.3} {:.1})", lch.l, lch.c, lch.h)
            } else {
                format!(
                    "oklch({:.3} {:.3} {:.1} / {:.2})",
                    lch.l, lch.c, lch.h, color.a
                )
            }
        }
    }
}

fn parse_hex_literal(bytes: &[u8]) -> Option<(usize, RgbaF32)> {
    let mut len = 1_usize;
    while len < bytes.len() && bytes[len].is_ascii_hexdigit() {
        len += 1;
    }
    if bytes.get(len).is_some_and(|b| is_ident_char(*b)) {
        return None;
    }
    let digits = &bytes[1..len];
    let color = match digits.len() {
        3 => RgbaF32::from_rgba8(
            hex_nibble(digits[0])? * 17,
            hex_nibble(digits[1])? * 17,
            hex_nibble(digits[2])? * 17,
            255,
        ),
        6 => RgbaF32::from_rgba8(
            hex_byte(digits[0], digits[1])?,
            hex_byte(digits[2], digits[3])?,
            hex_byte(digits[4], digits[5])?,
            255,
        ),
        8 => RgbaF32::from_rgba8(
            hex_byte(digits[0], digits[1])?,
            hex_byte(digits[2], digits[3])?,
            hex_byte(digits[4], digits[5])?,
            hex_byte(digits[6], digits[7])?,
        ),
        _ => return None,
    };
    Some((len, color))
}

fn parse_func_literal(line: &str, start: usize) -> Option<(usize, RgbaF32, ColorFormat)> {
    let rest = line.get(start..)?;
    let (prefix_len, format) = if starts_ci(rest, "rgba(") {
        (5, ColorFormat::Rgb)
    } else if starts_ci(rest, "rgb(") {
        (4, ColorFormat::Rgb)
    } else if starts_ci(rest, "hsla(") {
        (5, ColorFormat::Hsl)
    } else if starts_ci(rest, "hsl(") {
        (4, ColorFormat::Hsl)
    } else if starts_ci(rest, "oklch(") {
        (6, ColorFormat::Oklch)
    } else {
        return None;
    };
    let close_rel = rest[prefix_len..].find(')')?;
    let args_str = &rest[prefix_len..prefix_len + close_rel];
    let total_len = prefix_len + close_rel + 1;
    let color = match format {
        ColorFormat::Rgb => parse_rgb_args(args_str)?,
        ColorFormat::Hsl => parse_hsl_args(args_str)?,
        ColorFormat::Oklch => parse_oklch_args(args_str)?,
        ColorFormat::Hex => return None,
    };
    Some((total_len, color, format))
}

fn parse_rgb_args(args: &str) -> Option<RgbaF32> {
    let parts = split_color_args(args);
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let r = (parts[0].trim().parse::<f32>().ok()? / 255.0).clamp(0.0, 1.0);
    let g = (parts[1].trim().parse::<f32>().ok()? / 255.0).clamp(0.0, 1.0);
    let b = (parts[2].trim().parse::<f32>().ok()? / 255.0).clamp(0.0, 1.0);
    let a = if parts.len() == 4 {
        parse_alpha(parts[3])?
    } else {
        1.0
    };
    Some(RgbaF32::new(r, g, b, a))
}

fn parse_hsl_args(args: &str) -> Option<RgbaF32> {
    let parts = split_color_args(args);
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let h = parts[0]
        .trim()
        .trim_end_matches("deg")
        .parse::<f32>()
        .ok()?
        .rem_euclid(360.0);
    let s = parse_percent(parts[1])?;
    let l = parse_percent(parts[2])?;
    let a = if parts.len() == 4 {
        parse_alpha(parts[3])?
    } else {
        1.0
    };
    let (r, g, b) = hsl_to_rgb(h, s, l);
    Some(RgbaF32::new(r, g, b, a))
}

fn parse_oklch_args(args: &str) -> Option<RgbaF32> {
    let parts = split_color_args(args);
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let l_raw = parts[0].trim();
    let l = if let Some(pct) = l_raw.strip_suffix('%') {
        (pct.trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0)
    } else {
        l_raw.parse::<f32>().ok()?.clamp(0.0, 1.0)
    };
    let c = parts[1].trim().parse::<f32>().ok()?.max(0.0);
    let h = parts[2]
        .trim()
        .trim_end_matches("deg")
        .parse::<f32>()
        .ok()?
        .rem_euclid(360.0);
    let a = if parts.len() == 4 {
        parse_alpha(parts[3])?
    } else {
        1.0
    };
    let rgb = oklch_to_srgb(OklchColor { l, c, h });
    Some(RgbaF32::new(
        f32::from(rgb.r) / 255.0,
        f32::from(rgb.g) / 255.0,
        f32::from(rgb.b) / 255.0,
        a,
    ))
}

fn split_color_args(args: &str) -> Vec<&str> {
    args.split(|c: char| c == ',' || c == '/' || c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_percent(raw: &str) -> Option<f32> {
    let stripped = raw.trim().strip_suffix('%')?;
    let val = stripped.trim().parse::<f32>().ok()?;
    Some((val / 100.0).clamp(0.0, 1.0))
}

fn parse_alpha(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if let Some(pct) = trimmed.strip_suffix('%') {
        Some((pct.trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
    } else {
        Some(trimmed.parse::<f32>().ok()?.clamp(0.0, 1.0))
    }
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let l = 0.5 * (max + min);
    if delta <= f32::EPSILON {
        return (0.0, 0.0, l);
    }
    let s = delta / (1.0 - (2.0 * l - 1.0).abs()).max(f32::EPSILON);
    let h = if (max - r).abs() <= f32::EPSILON {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= f32::EPSILON {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - 0.5 * c;
    let (r1, g1, b1) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r1 + m, g1 + m, b1 + m)
}

fn starts_ci(haystack: &str, prefix: &str) -> bool {
    haystack
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8
}
