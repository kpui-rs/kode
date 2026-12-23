// @author kongweiguang

//! Checked single-frame pixel decoding for supported raster previews.

use std::io::Cursor;

use png::{ColorType, Transformations};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use super::{ImageFormat, MediaError, sniff_image_dimensions};
use crate::{MAX_IMAGE_RGBA_BYTES, MAX_IMAGE_SIDE_PX};

/// A fully decoded, tightly packed, row-major RGBA8 raster image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// Source container format.
    pub format: ImageFormat,
    /// Four bytes per pixel in red, green, blue, alpha order.
    pub rgba: Vec<u8>,
}

/// Decodes PNG or JPEG pixels after validating dimensions before the RGBA allocation.
pub fn decode_image(bytes: &[u8]) -> Result<DecodedImage, MediaError> {
    let dimensions = sniff_image_dimensions(bytes)?;
    let rgba_len = checked_rgba_len(dimensions.width, dimensions.height)?;
    match dimensions.format {
        ImageFormat::Png => decode_png(bytes, dimensions.width, dimensions.height, rgba_len),
        ImageFormat::Jpeg => decode_jpeg(bytes, dimensions.width, dimensions.height, rgba_len),
        _ => Err(MediaError::UnsupportedDecodeFormat),
    }
}

/// Computes the checked RGBA byte count after enforcing both hard image limits.
fn checked_rgba_len(width: u32, height: u32) -> Result<usize, MediaError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_SIDE_PX || height > MAX_IMAGE_SIDE_PX {
        return Err(MediaError::ImageBudgetExceeded);
    }
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|bytes| *bytes <= MAX_IMAGE_RGBA_BYTES)
        .ok_or(MediaError::ImageBudgetExceeded)?;
    usize::try_from(bytes).map_err(|_| MediaError::ImageBudgetExceeded)
}

/// Decodes one non-animated PNG while reserving only the validated RGBA surface.
fn decode_png(
    bytes: &[u8],
    expected_width: u32,
    expected_height: u32,
    rgba_len: usize,
) -> Result<DecodedImage, MediaError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_limits(png::Limits {
        bytes: usize::try_from(MAX_IMAGE_RGBA_BYTES)
            .map_err(|_| MediaError::ImageBudgetExceeded)?,
    });
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| MediaError::DecodeFailed)?;
    let info = reader.info();
    if info.width != expected_width || info.height != expected_height {
        return Err(MediaError::DecodeFailed);
    }
    if info.animation_control.is_some() {
        return Err(MediaError::AnimatedPng);
    }
    let output_len = reader
        .output_buffer_size()
        .ok_or(MediaError::DecodeFailed)?;
    if output_len > rgba_len {
        return Err(MediaError::ImageBudgetExceeded);
    }

    let mut rgba = reserve_pixels(rgba_len)?;
    let output = reader
        .next_frame(&mut rgba)
        .map_err(|_| MediaError::DecodeFailed)?;
    if output.width != expected_width || output.height != expected_height {
        return Err(MediaError::DecodeFailed);
    }
    let pixel_count = usize::try_from(expected_width)
        .ok()
        .and_then(|width| {
            usize::try_from(expected_height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(MediaError::ImageBudgetExceeded)?;
    expand_png_pixels(
        &mut rgba,
        output.buffer_size(),
        pixel_count,
        output.color_type,
        output.bit_depth,
    )?;
    Ok(DecodedImage {
        width: expected_width,
        height: expected_height,
        format: ImageFormat::Png,
        rgba,
    })
}

/// Converts the PNG decoder's expanded 8-bit channels in place without a second surface.
fn expand_png_pixels(
    pixels: &mut [u8],
    source_len: usize,
    pixel_count: usize,
    color_type: ColorType,
    bit_depth: png::BitDepth,
) -> Result<(), MediaError> {
    if bit_depth != png::BitDepth::Eight {
        return Err(MediaError::DecodeFailed);
    }
    let channels = match color_type {
        ColorType::Grayscale => 1,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
        ColorType::Indexed => return Err(MediaError::DecodeFailed),
    };
    if pixel_count.checked_mul(channels) != Some(source_len)
        || pixel_count.checked_mul(4) != Some(pixels.len())
    {
        return Err(MediaError::DecodeFailed);
    }
    if channels == 4 {
        return Ok(());
    }

    for pixel in (0..pixel_count).rev() {
        let input = pixel
            .checked_mul(channels)
            .ok_or(MediaError::DecodeFailed)?;
        let output = pixel.checked_mul(4).ok_or(MediaError::DecodeFailed)?;
        let red = *pixels.get(input).ok_or(MediaError::DecodeFailed)?;
        let green = if channels >= 3 {
            *pixels.get(input + 1).ok_or(MediaError::DecodeFailed)?
        } else {
            red
        };
        let blue = if channels >= 3 {
            *pixels.get(input + 2).ok_or(MediaError::DecodeFailed)?
        } else {
            red
        };
        let alpha = if channels == 2 {
            *pixels.get(input + 1).ok_or(MediaError::DecodeFailed)?
        } else {
            u8::MAX
        };
        let target = pixels
            .get_mut(output..output + 4)
            .ok_or(MediaError::DecodeFailed)?;
        target.copy_from_slice(&[red, green, blue, alpha]);
    }
    Ok(())
}

/// Decodes a JPEG into RGBA after separately checking its parsed frame dimensions.
fn decode_jpeg(
    bytes: &[u8],
    expected_width: u32,
    expected_height: u32,
    rgba_len: usize,
) -> Result<DecodedImage, MediaError> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(
            usize::try_from(MAX_IMAGE_SIDE_PX).map_err(|_| MediaError::ImageBudgetExceeded)?,
        )
        .set_max_height(
            usize::try_from(MAX_IMAGE_SIDE_PX).map_err(|_| MediaError::ImageBudgetExceeded)?,
        );
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|_| MediaError::DecodeFailed)?;
    let info = decoder.info().ok_or(MediaError::DecodeFailed)?;
    if u32::from(info.width) != expected_width || u32::from(info.height) != expected_height {
        return Err(MediaError::DecodeFailed);
    }
    let output_len = decoder
        .output_buffer_size()
        .ok_or(MediaError::DecodeFailed)?;
    if output_len != rgba_len {
        return Err(MediaError::DecodeFailed);
    }
    let mut rgba = reserve_pixels(rgba_len)?;
    decoder
        .decode_into(&mut rgba)
        .map_err(|_| MediaError::DecodeFailed)?;
    Ok(DecodedImage {
        width: expected_width,
        height: expected_height,
        format: ImageFormat::Jpeg,
        rgba,
    })
}

/// Reserves and initializes one surface only after the checked byte budget has passed.
fn reserve_pixels(bytes: usize) -> Result<Vec<u8>, MediaError> {
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(bytes)
        .map_err(|_| MediaError::AllocationFailed)?;
    pixels.resize(bytes, 0);
    Ok(pixels)
}
