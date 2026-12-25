// @author kongweiguang
#![deny(unsafe_code)]

//! Lossless 24-bit `TrueColor` passthrough and WCAG relative-luminance contrast protection.

/// Default minimum foreground/background contrast ratio (`terminal.minimumContrastRatio`).
pub(crate) const DEFAULT_MIN_CONTRAST_RATIO: f32 = 3.0; // TOKEN-ALLOW: WCAG 2.1 minimum contrast ratio coefficient

/// Resolves exact 24-bit `(fg_rgba, bg_rgba)` without lossy 49-slot quantization.
///
/// When contrast between `fg_rgba` and `bg_rgba` falls below `min_ratio`, nudges the foreground
/// lightness away from the background until `wcag_contrast_ratio >= min_ratio`.
#[must_use]
pub(crate) fn resolve_truecolor_rgba(fg_rgba: u32, bg_rgba: u32, min_ratio: f32) -> (u32, u32) {
    let adjusted_fg = enforce_min_contrast(fg_rgba, bg_rgba, min_ratio);
    (adjusted_fg, bg_rgba)
}

/// Computes the WCAG 2.1 contrast ratio (`1.0..=21.0`) between two packed `0xRR_GG_BB_AA` colors.
#[must_use]
pub(crate) fn wcag_contrast_ratio(fg_rgba: u32, bg_rgba: u32) -> f32 {
    let l1 = relative_luminance(fg_rgba);
    let l2 = relative_luminance(bg_rgba);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Adjusts `fg_rgba` along the lightness axis until its contrast against `bg_rgba` meets `min_ratio`.
#[must_use]
pub(crate) fn enforce_min_contrast(fg_rgba: u32, bg_rgba: u32, min_ratio: f32) -> u32 {
    if min_ratio <= 1.0 || wcag_contrast_ratio(fg_rgba, bg_rgba) >= min_ratio {
        return fg_rgba;
    }
    let alpha = fg_rgba & 0xFF;
    let bg_lum = relative_luminance(bg_rgba);
    let lighten = bg_lum < 0.5;
    let (r, g, b) = unpack_rgb_f32(fg_rgba);
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    let mut best = fg_rgba;
    for _ in 0..12 {
        let mid = (lo + hi) * 0.5;
        let nr = if lighten { r + (1.0 - r) * mid } else { r * (1.0 - mid) };
        let ng = if lighten { g + (1.0 - g) * mid } else { g * (1.0 - mid) };
        let nb = if lighten { b + (1.0 - b) * mid } else { b * (1.0 - mid) };
        let candidate = pack_rgba_f32(nr, ng, nb, alpha);
        if wcag_contrast_ratio(candidate, bg_rgba) >= min_ratio {
            best = candidate;
            hi = mid;
        } else {
            lo = mid;
        }
    }
    if wcag_contrast_ratio(best, bg_rgba) >= min_ratio {
        best
    } else if lighten {
        0xFFFF_FF00 | alpha // TOKEN-ALLOW: packed RGBA white contrast fallback
    } else {
        alpha
    }
}

fn relative_luminance(rgba: u32) -> f32 {
    let (r, g, b) = unpack_rgb_f32(rgba);
    0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b)
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn unpack_rgb_f32(rgba: u32) -> (f32, f32, f32) {
    let r = ((rgba >> 24) & 0xFF) as f32 / 255.0;
    let g = ((rgba >> 16) & 0xFF) as f32 / 255.0;
    let b = ((rgba >> 8) & 0xFF) as f32 / 255.0;
    (r, g, b)
}

fn pack_rgba_f32(r: f32, g: f32, b: f32, alpha: u32) -> u32 {
    let rb = (r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let gb = (g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let bb = (b.clamp(0.0, 1.0) * 255.0).round() as u32;
    (rb << 24) | (gb << 16) | (bb << 8) | alpha
}
