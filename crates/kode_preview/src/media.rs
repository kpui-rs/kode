// @author kongweiguang

//! Bounded offline raster header inspection, SVG structure checks, and canvas transforms.

mod decode;
mod resolve;
mod sniff;
mod svg;
mod transform;

#[cfg(test)]
mod tests;

pub use decode::{DecodedImage, decode_image};
pub use resolve::{
    DecodedLocalAsset, LocalPathError, MAX_LOCAL_IMAGE_FILE_BYTES, MAX_LOCAL_SVG_FILE_BYTES,
    decode_local_image_file, resolve_local_image_path, resolve_local_markdown_link,
};
pub use sniff::{ImageDimensions, ImageFormat, sniff_image_dimensions};
pub use svg::{SvgPrimitive, SvgValidation, extract_svg_primitives, validate_svg};
pub use transform::PreviewTransform;

/// Failure returned by an image, SVG, or viewport transform boundary.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaError {
    /// Header bytes do not contain a complete supported image dimension header.
    UnsupportedOrCorruptImage,
    /// Image dimensions violate the configured side or RGBA8 byte limit.
    ImageBudgetExceeded,
    /// SVG markup has an invalid tag, attribute boundary, or closing-tag sequence.
    InvalidSvg,
    /// SVG markup contains a remote HTTP or HTTPS URL.
    ExternalSvgUrl,
    /// SVG markup contains a script element.
    SvgScript,
    /// SVG element and path count exceeds the configured budget.
    SvgComplexityExceeded,
    /// SVG nesting depth exceeds the bounded validator stack.
    SvgNestingExceeded,
    /// Pan or zoom input contains a non-finite or non-positive value.
    InvalidTransform,
    /// Raster bytes are truncated, malformed, or unsupported by the selected decoder.
    DecodeFailed,
    /// The requested raster format is recognized for inspection but has no pixel decoder.
    UnsupportedDecodeFormat,
    /// Animated PNG input is not accepted by the single-frame preview API.
    AnimatedPng,
    /// The decoded image buffer could not be reserved within the validated budget.
    AllocationFailed,
}

impl core::fmt::Display for MediaError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedOrCorruptImage => f.write_str("unsupported or truncated image header"),
            Self::ImageBudgetExceeded => f.write_str("image dimensions exceed the preview budget"),
            Self::InvalidSvg => f.write_str("SVG markup is malformed"),
            Self::ExternalSvgUrl => f.write_str("SVG external network URLs are disabled"),
            Self::SvgScript => f.write_str("SVG script elements are disabled"),
            Self::SvgComplexityExceeded => f.write_str("SVG node and path budget exceeded"),
            Self::SvgNestingExceeded => f.write_str("SVG nesting depth exceeded"),
            Self::InvalidTransform => f.write_str("preview transform input is invalid"),
            Self::DecodeFailed => f.write_str("image pixel data is malformed or unsupported"),
            Self::UnsupportedDecodeFormat => f.write_str("image format has no pixel decoder"),
            Self::AnimatedPng => f.write_str("animated PNG is not supported by the preview"),
            Self::AllocationFailed => f.write_str("image pixel buffer allocation failed"),
        }
    }
}

impl core::error::Error for MediaError {}
