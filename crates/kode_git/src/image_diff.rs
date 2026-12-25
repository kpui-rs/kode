// @author kongweiguang
#![deny(unsafe_code)]

//! Image diff format detection, pure-Rust dimension metadata parsing, and mode state.

/// Supported image formats routed to the dedicated Image Diff viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
    Ico,
    Svg,
}

impl ImageFormat {
    /// Detects a supported image format from file extension.
    #[must_use]
    pub fn from_path(path: &str) -> Option<Self> {
        let lower = path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(path)
            .to_ascii_lowercase();
        let ext = lower.rsplit_once('.')?.1;
        match ext {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            "gif" => Some(Self::Gif),
            "bmp" => Some(Self::Bmp),
            "ico" => Some(Self::Ico),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }
}

/// Returns `true` when `path` should open in the Image Diff viewer.
#[must_use]
pub fn is_image_path(path: &str) -> bool {
    ImageFormat::from_path(path).is_some()
}

/// Display modes supported by the Image Diff viewer toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ImageDiffMode {
    #[default]
    Fit,
    ActualSize,
    /// Horizontal divider ratio strictly clamped to `0.0..=1.0`.
    Split(f32),
    /// Onion-skin overlay opacity strictly clamped to `0.0..=1.0`.
    OnionSkin(f32),
}

/// Lightweight image metadata parsed directly from file header bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageMetadata {
    pub format: ImageFormat,
    pub width_px: Option<u32>,
    pub height_px: Option<u32>,
    pub byte_len: usize,
}

impl ImageMetadata {
    /// Parses format, dimensions (when header matches), and byte length without decoding pixels.
    #[must_use]
    pub fn parse(path: &str, bytes: &[u8]) -> Option<Self> {
        let format = ImageFormat::from_path(path)?;
        let dims = match format {
            ImageFormat::Png => parse_png_dims(bytes),
            ImageFormat::Gif => parse_gif_dims(bytes),
            ImageFormat::Bmp => parse_bmp_dims(bytes),
            ImageFormat::Jpeg => parse_jpeg_dims(bytes),
            ImageFormat::Webp => parse_webp_dims(bytes),
            ImageFormat::Svg => parse_svg_dims(bytes),
            ImageFormat::Ico => parse_ico_dims(bytes),
        };
        Some(Self {
            format,
            width_px: dims.map(|(w, _)| w),
            height_px: dims.map(|(_, h)| h),
            byte_len: bytes.len(),
        })
    }
}

/// Combined before/after metadata and delta caption for the Image Diff toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageDiffSnapshot {
    pub old: Option<ImageMetadata>,
    pub new: Option<ImageMetadata>,
}

impl ImageDiffSnapshot {
    /// Computes an Image Diff snapshot from raw old/new bytes.
    #[must_use]
    pub fn from_bytes(path: &str, old_bytes: Option<&[u8]>, new_bytes: Option<&[u8]>) -> Self {
        Self {
            old: old_bytes.and_then(|b| ImageMetadata::parse(path, b)),
            new: new_bytes.and_then(|b| ImageMetadata::parse(path, b)),
        }
    }

    /// Returns the signed byte-size delta (`new - old`).
    #[must_use]
    pub fn size_delta_bytes(&self) -> i64 {
        let old_len = self.old.map_or(0_i64, |m| m.byte_len as i64);
        let new_len = self.new.map_or(0_i64, |m| m.byte_len as i64);
        new_len - old_len
    }

    /// Formats a compact toolbar badge such as `1024x768 (+12.4 KiB)`.
    #[must_use]
    pub fn format_delta_badge(&self) -> String {
        let dims = self
            .new
            .or(self.old)
            .and_then(|m| Some((m.width_px?, m.height_px?)))
            .map_or_else(|| "unknown".to_owned(), |(w, h)| format!("{w}x{h}"));
        let delta = self.size_delta_bytes();
        let sign = if delta >= 0 { '+' } else { '-' };
        let abs = delta.unsigned_abs();
        let size_str = if abs >= 1024 {
            format!("{sign}{:.1} KiB", abs as f64 / 1024.0)
        } else {
            format!("{sign}{abs} B")
        };
        format!("{dims} ({size_str})")
    }
}

fn parse_png_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes.get(..8)? != SIG || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((w, h))
}

fn parse_gif_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 || !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return None;
    }
    let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    Some((w, h))
}

fn parse_bmp_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 26 || !bytes.starts_with(b"BM") {
        return None;
    }
    let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
    let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
    Some((w, h))
}

fn parse_ico_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 8 || bytes[0..4] != [0, 0, 1, 0] {
        return None;
    }
    let w = if bytes[6] == 0 { 256 } else { u32::from(bytes[6]) };
    let h = if bytes[7] == 0 { 256 } else { u32::from(bytes[7]) };
    Some((w, h))
}

fn parse_webp_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    if &bytes[12..16] == b"VP8X" {
        let w = 1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
        let h = 1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
        return Some((w, h));
    }
    None
}

fn parse_jpeg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2_usize;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if matches!(marker, 0xC0 | 0xC2) {
            let h = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]));
            return Some((w, h));
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let seg_len = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
        if seg_len < 2 {
            break;
        }
        i = i.saturating_add(2 + seg_len);
    }
    None
}

fn parse_svg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let idx = text.find("viewBox=")?;
    let rest = &text[idx + 8..];
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = rest[1..].split(quote).next()?;
    let nums: Vec<f32> = inner
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
        Some((nums[2].round() as u32, nums[3].round() as u32))
    } else {
        None
    }
}
