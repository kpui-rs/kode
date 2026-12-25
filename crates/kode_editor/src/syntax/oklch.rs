// @author kongweiguang
#![deny(unsafe_code)]

//! Exact sRGB <-> OKLCH color conversions and WCAG 2.1 contrast clamping.

/// Straight 8-bit sRGB color triplet used for theme derivation and contrast verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    /// Constructs an sRGB triplet from 8-bit channels.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Packs channels into `[r, g, b]`.
    #[must_use]
    pub const fn to_array(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }
}

/// Perceptually uniform OKLCH color (`l` in `0..=1`, `c >= 0`, `h` in degrees `0..360`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OklchColor {
    pub l: f32,
    pub c: f32,
    pub h: f32,
}

/// Converts an 8-bit sRGB color to OKLCH using the Bjorn Ottosson matrix specification.
#[must_use]
pub fn srgb_to_oklch(color: RgbColor) -> OklchColor {
    let r = srgb_channel_to_linear(f32::from(color.r) / 255.0);
    let g = srgb_channel_to_linear(f32::from(color.g) / 255.0);
    let b = srgb_channel_to_linear(f32::from(color.b) / 255.0);

    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    let ok_l = 0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_;
    let ok_a = 1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_;
    let ok_b = 0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_;

    let c = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let h = ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0);
    OklchColor { l: ok_l, c, h }
}

/// Converts an OKLCH color back to 8-bit sRGB, softly reducing chroma if needed to fit gamut.
#[must_use]
pub fn oklch_to_srgb(color: OklchColor) -> RgbColor {
    let l = color.l.clamp(0.0, 1.0);
    let mut c = color.c.max(0.0);
    let h_rad = color.h.to_radians();
    let cos_h = h_rad.cos();
    let sin_h = h_rad.sin();

    // Binary-search chroma downward only when out of sRGB gamut so lightness and hue stay intact.
    let mut rgb = oklch_to_linear_rgb(l, c, cos_h, sin_h);
    if !in_unit_gamut(rgb) {
        let mut lo = 0.0_f32;
        let mut hi = c;
        for _ in 0..16 {
            let mid = 0.5 * (lo + hi);
            let probe = oklch_to_linear_rgb(l, mid, cos_h, sin_h);
            if in_unit_gamut(probe) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        c = lo;
        rgb = oklch_to_linear_rgb(l, c, cos_h, sin_h);
    }

    RgbColor {
        r: linear_to_srgb_u8(rgb[0]),
        g: linear_to_srgb_u8(rgb[1]),
        b: linear_to_srgb_u8(rgb[2]),
    }
}

/// Computes the WCAG 2.1 relative luminance for an sRGB color.
#[must_use]
pub fn relative_luminance(color: RgbColor) -> f32 {
    let r = srgb_channel_to_linear(f32::from(color.r) / 255.0);
    let g = srgb_channel_to_linear(f32::from(color.g) / 255.0);
    let b = srgb_channel_to_linear(f32::from(color.b) / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Computes the WCAG 2.1 contrast ratio (`1.0..=21.0`) between two sRGB colors.
#[must_use]
pub fn contrast_ratio(a: RgbColor, b: RgbColor) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Nudges OKLCH lightness monotonically until `color` meets `min_ratio` against `bg`.
#[must_use]
pub fn ensure_contrast(color: RgbColor, bg: RgbColor, min_ratio: f32, is_dark: bool) -> RgbColor {
    if contrast_ratio(color, bg) >= min_ratio {
        return color;
    }
    let mut lch = srgb_to_oklch(color);
    let target_l = if is_dark { 0.99_f32 } else { 0.05_f32 };
    let mut lo = lch.l;
    let mut hi = target_l;
    for _ in 0..20 {
        let mid = 0.5 * (lo + hi);
        lch.l = mid;
        let candidate = oklch_to_srgb(lch);
        if contrast_ratio(candidate, bg) >= min_ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    lch.l = hi;
    let adjusted = oklch_to_srgb(lch);
    if contrast_ratio(adjusted, bg) >= min_ratio {
        adjusted
    } else if is_dark {
        RgbColor::new(0xFF, 0xFF, 0xFF)
    } else {
        RgbColor::new(0x00, 0x00, 0x00)
    }
}

fn srgb_channel_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let clamped = c.clamp(0.0, 1.0);
    let srgb = if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round().clamp(0.0, 255.0) as u8
}

fn oklch_to_linear_rgb(l: f32, c: f32, cos_h: f32, sin_h: f32) -> [f32; 3] {
    let a = c * cos_h;
    let b = c * sin_h;
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;
    [
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ]
}

fn in_unit_gamut(rgb: [f32; 3]) -> bool {
    rgb.iter().all(|&v| (-0.0001..=1.0001).contains(&v))
}
