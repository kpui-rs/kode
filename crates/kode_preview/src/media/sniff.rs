// @author kongweiguang

//! Panic-free dimension extraction for supported raster container headers.

use crate::{MAX_IMAGE_SIDE_PX, MediaError, validate_preview_image_dimensions};

/// Raster container kind recognized by the bounded header sniffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    /// Portable Network Graphics.
    Png,
    /// Joint Photographic Experts Group.
    Jpeg,
    /// Windows bitmap.
    Bmp,
    /// Graphics Interchange Format.
    Gif,
    /// Web Picture format.
    WebP,
    /// Windows Icon container format.
    Ico,
}

/// Validated decoded image width, height, and pixel count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageDimensions {
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// Width multiplied by height after validation.
    pub pixels: u64,
    /// Container format whose header supplied the dimensions.
    pub format: ImageFormat,
}

/// Sniffs a supported image header and rejects invalid dimensions before decoder allocation.
pub fn sniff_image_dimensions(bytes: &[u8]) -> Result<ImageDimensions, MediaError> {
    let (format, width, height) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        sniff_png(bytes)?
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        sniff_gif(bytes)?
    } else if bytes.starts_with(b"BM") {
        sniff_bmp(bytes)?
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        sniff_webp(bytes)?
    } else if bytes.starts_with(b"\xff\xd8") {
        sniff_jpeg(bytes)?
    } else if bytes.starts_with(&[0, 0, 1, 0]) {
        sniff_ico(bytes)?
    } else {
        return Err(MediaError::UnsupportedOrCorruptImage);
    };
    if width > MAX_IMAGE_SIDE_PX || height > MAX_IMAGE_SIDE_PX {
        return Err(MediaError::ImageBudgetExceeded);
    }
    let pixels = validate_preview_image_dimensions(width, height)
        .map_err(|_| MediaError::ImageBudgetExceeded)?;
    Ok(ImageDimensions {
        width,
        height,
        pixels,
        format,
    })
}

/// Reads a PNG IHDR size after checking the complete fixed header and chunk marker.
fn sniff_png(bytes: &[u8]) -> Result<(ImageFormat, u32, u32), MediaError> {
    if bytes.get(8..16) != Some(&[0, 0, 0, 13, b'I', b'H', b'D', b'R']) {
        return Err(MediaError::UnsupportedOrCorruptImage);
    }
    let width = read_be_u32(bytes, 16)?;
    let height = read_be_u32(bytes, 20)?;
    Ok((ImageFormat::Png, width, height))
}

/// Reads the logical screen dimensions from a complete GIF logical screen descriptor.
fn sniff_gif(bytes: &[u8]) -> Result<(ImageFormat, u32, u32), MediaError> {
    let width = u32::from(read_le_u16(bytes, 6)?);
    let height = u32::from(read_le_u16(bytes, 8)?);
    Ok((ImageFormat::Gif, width, height))
}

/// Reads supported Windows bitmap DIB dimensions, including top-down signed heights.
fn sniff_bmp(bytes: &[u8]) -> Result<(ImageFormat, u32, u32), MediaError> {
    let dib_size = read_le_u32(bytes, 14)?;
    let (width, height) = if dib_size == 12 {
        if bytes.len() < 26 {
            return Err(MediaError::UnsupportedOrCorruptImage);
        }
        (
            u32::from(read_le_u16(bytes, 18)?),
            u32::from(read_le_u16(bytes, 20)?),
        )
    } else if dib_size >= 40 {
        let header_size =
            usize::try_from(dib_size).map_err(|_| MediaError::UnsupportedOrCorruptImage)?;
        let header_end = 14_usize
            .checked_add(header_size)
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        if bytes.len() < header_end {
            return Err(MediaError::UnsupportedOrCorruptImage);
        }
        let signed_width = read_le_i32(bytes, 18)?;
        let signed_height = read_le_i32(bytes, 22)?;
        if signed_width <= 0 || signed_height == 0 {
            return Err(MediaError::ImageBudgetExceeded);
        }
        (
            u32::try_from(signed_width).map_err(|_| MediaError::ImageBudgetExceeded)?,
            signed_height.unsigned_abs(),
        )
    } else {
        return Err(MediaError::UnsupportedOrCorruptImage);
    };
    Ok((ImageFormat::Bmp, width, height))
}

/// Walks bounded `WebP` chunks until it finds VP8, VP8L, or VP8X dimensions.
fn sniff_webp(bytes: &[u8]) -> Result<(ImageFormat, u32, u32), MediaError> {
    let mut cursor = 12_usize;
    while cursor.checked_add(8).is_some_and(|end| end <= bytes.len()) {
        let kind = bytes
            .get(cursor..cursor + 4)
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        let chunk_size = usize::try_from(read_le_u32(bytes, cursor + 4)?)
            .map_err(|_| MediaError::UnsupportedOrCorruptImage)?;
        let data_start = cursor
            .checked_add(8)
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        let data_end = data_start
            .checked_add(chunk_size)
            .filter(|end| *end <= bytes.len())
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        if kind == b"VP8X" {
            if chunk_size < 10 {
                return Err(MediaError::UnsupportedOrCorruptImage);
            }
            let width = read_le_u24(bytes, data_start + 4)?.saturating_add(1);
            let height = read_le_u24(bytes, data_start + 7)?.saturating_add(1);
            return Ok((ImageFormat::WebP, width, height));
        }
        if kind == b"VP8L" {
            if chunk_size < 5 || bytes.get(data_start) != Some(&0x2f) {
                return Err(MediaError::UnsupportedOrCorruptImage);
            }
            let b1 = u32::from(
                *bytes
                    .get(data_start + 1)
                    .ok_or(MediaError::UnsupportedOrCorruptImage)?,
            );
            let b2 = u32::from(
                *bytes
                    .get(data_start + 2)
                    .ok_or(MediaError::UnsupportedOrCorruptImage)?,
            );
            let b3 = u32::from(
                *bytes
                    .get(data_start + 3)
                    .ok_or(MediaError::UnsupportedOrCorruptImage)?,
            );
            let b4 = u32::from(
                *bytes
                    .get(data_start + 4)
                    .ok_or(MediaError::UnsupportedOrCorruptImage)?,
            );
            let width = 1 + b1 + ((b2 & 0x3f) << 8);
            let height = 1 + (b2 >> 6) + (b3 << 2) + ((b4 & 0x0f) << 10);
            return Ok((ImageFormat::WebP, width, height));
        }
        if kind == b"VP8 " {
            if chunk_size < 10
                || bytes.get(data_start + 3..data_start + 6) != Some(&[0x9d, 0x01, 0x2a])
            {
                return Err(MediaError::UnsupportedOrCorruptImage);
            }
            let width = u32::from(read_le_u16(bytes, data_start + 6)?) & 0x3fff;
            let height = u32::from(read_le_u16(bytes, data_start + 8)?) & 0x3fff;
            return Ok((ImageFormat::WebP, width, height));
        }
        let padded = chunk_size
            .checked_add(chunk_size & 1)
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        cursor = data_start
            .checked_add(padded)
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        if cursor > data_end.saturating_add(1) {
            return Err(MediaError::UnsupportedOrCorruptImage);
        }
    }
    Err(MediaError::UnsupportedOrCorruptImage)
}

/// Scans JPEG marker segments until a supported start-of-frame header supplies dimensions.
fn sniff_jpeg(bytes: &[u8]) -> Result<(ImageFormat, u32, u32), MediaError> {
    let mut cursor = 2_usize;
    while cursor < bytes.len() {
        while bytes.get(cursor) == Some(&0xff) {
            cursor += 1;
        }
        let marker = *bytes
            .get(cursor)
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        cursor += 1;
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let segment_length = usize::from(read_be_u16(bytes, cursor)?);
        if segment_length < 2 {
            return Err(MediaError::UnsupportedOrCorruptImage);
        }
        let segment_end = cursor
            .checked_add(segment_length)
            .filter(|end| *end <= bytes.len())
            .ok_or(MediaError::UnsupportedOrCorruptImage)?;
        if is_jpeg_sof(marker) {
            if segment_length < 7 {
                return Err(MediaError::UnsupportedOrCorruptImage);
            }
            let height = u32::from(read_be_u16(bytes, cursor + 3)?);
            let width = u32::from(read_be_u16(bytes, cursor + 5)?);
            return Ok((ImageFormat::Jpeg, width, height));
        }
        cursor = segment_end;
    }
    Err(MediaError::UnsupportedOrCorruptImage)
}

/// Reads the largest icon entry dimensions from a Windows ICO directory header.
fn sniff_ico(bytes: &[u8]) -> Result<(ImageFormat, u32, u32), MediaError> {
    let count = usize::from(read_le_u16(bytes, 4)?);
    if count == 0 {
        return Err(MediaError::UnsupportedOrCorruptImage);
    }
    let mut best_w = 0_u32;
    let mut best_h = 0_u32;
    let mut best_area = 0_u64;
    for idx in 0..count.min(256) {
        let off = 6_usize.saturating_add(idx.saturating_mul(16));
        let Some(entry) = bytes.get(off..off.saturating_add(16)) else {
            return Err(MediaError::UnsupportedOrCorruptImage);
        };
        let w = if entry[0] == 0 { 256 } else { u32::from(entry[0]) };
        let h = if entry[1] == 0 { 256 } else { u32::from(entry[1]) };
        let area = u64::from(w).saturating_mul(u64::from(h));
        if area > best_area {
            best_w = w;
            best_h = h;
            best_area = area;
        }
    }
    Ok((ImageFormat::Ico, best_w, best_h))
}

/// Identifies JPEG frame markers that carry width and height fields.
fn is_jpeg_sof(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
}

/// Reads a big-endian 16-bit value with checked bounds.
fn read_be_u16(bytes: &[u8], offset: usize) -> Result<u16, MediaError> {
    let pair = bytes
        .get(offset..offset.saturating_add(2))
        .ok_or(MediaError::UnsupportedOrCorruptImage)?;
    Ok(u16::from_be_bytes([pair[0], pair[1]]))
}

/// Reads a big-endian 32-bit value with checked bounds.
fn read_be_u32(bytes: &[u8], offset: usize) -> Result<u32, MediaError> {
    let word = bytes
        .get(offset..offset.saturating_add(4))
        .ok_or(MediaError::UnsupportedOrCorruptImage)?;
    Ok(u32::from_be_bytes([word[0], word[1], word[2], word[3]]))
}

/// Reads a little-endian 16-bit value with checked bounds.
fn read_le_u16(bytes: &[u8], offset: usize) -> Result<u16, MediaError> {
    let pair = bytes
        .get(offset..offset.saturating_add(2))
        .ok_or(MediaError::UnsupportedOrCorruptImage)?;
    Ok(u16::from_le_bytes([pair[0], pair[1]]))
}

/// Reads a little-endian signed 32-bit value with checked bounds.
fn read_le_i32(bytes: &[u8], offset: usize) -> Result<i32, MediaError> {
    let word = bytes
        .get(offset..offset.saturating_add(4))
        .ok_or(MediaError::UnsupportedOrCorruptImage)?;
    Ok(i32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

/// Reads a little-endian unsigned 32-bit value with checked bounds.
fn read_le_u32(bytes: &[u8], offset: usize) -> Result<u32, MediaError> {
    let word = bytes
        .get(offset..offset.saturating_add(4))
        .ok_or(MediaError::UnsupportedOrCorruptImage)?;
    Ok(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

/// Reads a little-endian 24-bit value with checked bounds.
fn read_le_u24(bytes: &[u8], offset: usize) -> Result<u32, MediaError> {
    let triplet = bytes
        .get(offset..offset.saturating_add(3))
        .ok_or(MediaError::UnsupportedOrCorruptImage)?;
    Ok(u32::from(triplet[0]) | (u32::from(triplet[1]) << 8) | (u32::from(triplet[2]) << 16))
}
