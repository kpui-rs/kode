// @author kongweiguang

use super::*;
use crate::{MAX_IMAGE_RGBA_BYTES, MAX_IMAGE_SIDE_PX, MAX_PREVIEW_IMAGE_PIXELS};

/// Checks raster sniffing against malformed, zero-sized, and oversized headers.
#[test]
fn raster_header_sniffer_rejects_bombs_zero_dimensions_and_truncation() {
    let fixtures = [
        (png_header(65_535, 65_535), ImageFormat::Png),
        (bmp_header(65_535, 65_535), ImageFormat::Bmp),
        (gif_header(65_535, 65_535), ImageFormat::Gif),
        (jpeg_header(65_535, 65_535), ImageFormat::Jpeg),
        (webp_vp8x_header(65_535, 65_535), ImageFormat::WebP),
    ];
    for (bytes, format) in fixtures {
        assert_eq!(
            sniff_image_dimensions(&bytes),
            Err(MediaError::ImageBudgetExceeded),
            "format {format:?}"
        );
    }
    for bytes in [
        png_header(0, 20),
        bmp_header(20, 0),
        gif_header(0, 1),
        jpeg_header(0, 1),
        webp_vp8_header(0, 1),
    ] {
        assert!(matches!(
            sniff_image_dimensions(&bytes),
            Err(MediaError::ImageBudgetExceeded)
        ));
    }
    for bytes in [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        b"GIF89a\x01".to_vec(),
        b"BM".to_vec(),
        {
            let mut bytes = vec![0_u8; 26];
            bytes[..2].copy_from_slice(b"BM");
            bytes[14..18].copy_from_slice(&40_u32.to_le_bytes());
            bytes
        },
        b"\xff\xd8\xff\xc0\x00".to_vec(),
        b"RIFF\x00\x00\x00\x00WEBP".to_vec(),
        b"not an image".to_vec(),
    ] {
        assert_eq!(
            sniff_image_dimensions(&bytes),
            Err(MediaError::UnsupportedOrCorruptImage)
        );
    }
}

/// Confirms the image side and RGBA byte budgets accept and reject expected surfaces.
#[test]
fn image_pixel_guard_matches_rgba_cap_and_accepts_maximum_valid_surface() {
    assert_eq!(MAX_IMAGE_SIDE_PX, 16_384);
    assert_eq!(MAX_IMAGE_RGBA_BYTES, 128 * 1024 * 1024);
    assert_eq!(MAX_PREVIEW_IMAGE_PIXELS, 32 * 1024 * 1024);
    assert_eq!(
        crate::validate_preview_image_dimensions(8192, 4096),
        Ok(MAX_PREVIEW_IMAGE_PIXELS)
    );
    assert!(crate::validate_preview_image_dimensions(8192, 8192).is_err());
    assert!(crate::validate_preview_image_dimensions(16_385, 1).is_err());
}

/// Checks decoded RGB, RGBA, indexed, and grayscale PNG pixels byte for byte.
#[test]
fn png_rgb_rgba_palette_and_grayscale_decode_to_golden_rgba_pixels() {
    let rgb = encode_png(
        2,
        1,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        &[255, 0, 0, 0, 255, 0],
    );
    let decoded = decode_image(&rgb).expect("RGB PNG should decode");
    assert_eq!(decoded.format, ImageFormat::Png);
    assert_eq!(decoded.rgba, [255, 0, 0, 255, 0, 255, 0, 255]);

    let rgba = encode_png(
        1,
        1,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        &[11, 22, 33, 44],
    );
    assert_eq!(
        decode_image(&rgba).expect("RGBA PNG should decode").rgba,
        [11, 22, 33, 44]
    );

    let grayscale = encode_png(
        2,
        1,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
        &[7, 241],
    );
    assert_eq!(
        decode_image(&grayscale)
            .expect("grayscale PNG should decode")
            .rgba,
        [7, 7, 7, 255, 241, 241, 241, 255]
    );

    let mut palette = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut palette, 2, 1);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette(vec![255, 0, 0, 0, 0, 255]);
        encoder.set_trns(vec![255, 80]);
        let mut writer = encoder.write_header().expect("palette header should write");
        writer
            .write_image_data(&[0, 1])
            .expect("palette pixels should write");
    }
    assert_eq!(
        decode_image(&palette)
            .expect("palette PNG should decode")
            .rgba,
        [255, 0, 0, 255, 0, 0, 255, 80]
    );
}

/// Checks a tiny embedded baseline JPEG fixture against its expected RGBA pixel.
#[test]
fn jpeg_baseline_fixture_decodes_to_golden_rgba_pixel() {
    let jpeg = decode_test_base64(JPEG_RED_1X1_BASE64);
    let image = decode_image(&jpeg).expect("baseline JPEG should decode");
    assert_eq!(image.format, ImageFormat::Jpeg);
    assert_eq!((image.width, image.height), (1, 1));
    assert_eq!(image.rgba, [254, 0, 0, 255]);
}

/// Verifies malformed and oversized image headers fail before surface allocation.
#[test]
fn malformed_and_oversized_rasters_are_rejected_before_surface_allocation() {
    assert_eq!(
        decode_image(&png_header(16_385, 1)),
        Err(MediaError::ImageBudgetExceeded)
    );
    assert_eq!(
        decode_image(&png_header(20_000, 20_000)),
        Err(MediaError::ImageBudgetExceeded)
    );
    assert_eq!(
        decode_image(&jpeg_header(16_385, 1)),
        Err(MediaError::ImageBudgetExceeded)
    );
    assert_eq!(
        decode_image(&jpeg_header(20_000, 20_000)),
        Err(MediaError::ImageBudgetExceeded)
    );
    assert!(decode_image(b"\x89PNG\r\n\x1a\n\x00\x00\x00").is_err());
    assert!(decode_image(b"\xff\xd8\xff\xc0\x00\x11\x08").is_err());
}

/// Checks SVG structure, remote URL, script, and complexity rejection paths.
#[test]
fn svg_validator_enforces_node_path_url_script_and_depth_limits() {
    let valid = validate_svg("<svg><g><path d=\"M0 0\"/></g></svg>")
        .unwrap_or_else(|error| panic!("valid SVG rejected: {error}"));
    assert_eq!(valid.nodes, 3);
    assert_eq!(valid.paths, 1);
    assert_eq!(valid.max_depth, 2);

    let many_nodes = format!(
        "<svg>{}</svg>",
        "<rect/>".repeat(crate::MAX_SVG_NODES_AND_PATHS)
    );
    assert_eq!(
        validate_svg(&many_nodes),
        Err(MediaError::SvgComplexityExceeded)
    );
    assert_eq!(
        validate_svg("<svg><image href=\"https://example.invalid/x\"/></svg>"),
        Err(MediaError::ExternalSvgUrl)
    );
    assert_eq!(
        validate_svg("<svg><script>alert(1)</script></svg>"),
        Err(MediaError::SvgScript)
    );
    let deep = format!("<svg>{}{}</svg>", "<g>".repeat(128), "</g>".repeat(128));
    assert_eq!(validate_svg(&deep), Err(MediaError::SvgNestingExceeded));
    assert_eq!(validate_svg("<svg><g></svg>"), Err(MediaError::InvalidSvg));
}

/// Ensures pan and pointer-centered zoom preserve finite viewport state.
#[test]
fn preview_transform_pans_and_zooms_around_the_pointer() {
    let mut transform = PreviewTransform::default();
    assert!(transform.pan(10.0, -3.0).is_ok());
    assert!(transform.zoom_at(2.0, 20.0, 10.0).is_ok());
    assert_eq!(transform.scale(), 2.0);
    assert_eq!(transform.translate_x(), 0.0);
    assert_eq!(transform.translate_y(), -16.0);
    assert_eq!(
        transform.zoom_at(f32::NAN, 0.0, 0.0),
        Err(MediaError::InvalidTransform)
    );
}

/// Encodes a compact test PNG with the requested source pixel representation.
fn encode_png(
    width: u32,
    height: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    pixels: &[u8],
) -> Vec<u8> {
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        let mut writer = encoder.write_header().expect("PNG header should write");
        writer
            .write_image_data(pixels)
            .expect("PNG pixel data should write");
    }
    output
}

/// Decodes the tiny embedded JPEG fixture without adding a production base64 dependency.
fn decode_test_base64(input: &str) -> Vec<u8> {
    let mut output = Vec::new();
    let mut accumulator = 0_u32;
    let mut bits = 0_u32;
    for byte in input.bytes() {
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        accumulator = (accumulator << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push(((accumulator >> bits) & 0xff) as u8);
        }
    }
    output
}

/// Builds the fixed PNG signature and IHDR dimension prefix.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes
}

/// Builds a minimal Windows DIB header prefix with signed dimensions.
fn bmp_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![0_u8; 54];
    bytes[0..2].copy_from_slice(b"BM");
    bytes[14..18].copy_from_slice(&40_u32.to_le_bytes());
    bytes[18..22].copy_from_slice(&(width as i32).to_le_bytes());
    bytes[22..26].copy_from_slice(&(height as i32).to_le_bytes());
    bytes
}

/// Builds a minimal GIF logical screen descriptor.
fn gif_header(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes
}

/// Builds one baseline JPEG start-of-frame segment with the supplied dimensions.
fn jpeg_header(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xc0, 0, 17, 8];
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    bytes
}

/// Builds a VP8 lossy `WebP` frame prefix with 14-bit dimensions.
fn webp_vp8_header(width: u16, height: u16) -> Vec<u8> {
    let mut bytes =
        b"RIFF\x16\x00\x00\x00WEBPVP8 \x0a\x00\x00\x00\x00\x00\x00\x9d\x01\x2a".to_vec();
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes
}

/// Builds a VP8X extended header with 24-bit minus-one dimensions.
fn webp_vp8x_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"RIFF\x16\x00\x00\x00WEBPVP8X\x0a\x00\x00\x00\x00\x00\x00\x00".to_vec();
    let width_minus_one = width.saturating_sub(1);
    let height_minus_one = height.saturating_sub(1);
    bytes.extend_from_slice(&[
        width_minus_one as u8,
        (width_minus_one >> 8) as u8,
        (width_minus_one >> 16) as u8,
        height_minus_one as u8,
        (height_minus_one >> 8) as u8,
        (height_minus_one >> 16) as u8,
    ]);
    bytes
}

const JPEG_RED_1X1_BASE64: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQH/2wBDAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQH/wAARCAABAAEDAREAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwD8X6/ynP8Av4P/2Q==";
