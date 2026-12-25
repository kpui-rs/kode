// @author kongweiguang
#![deny(unsafe_code)]

//! Preview helper routines: Hex window snapshot builder, premultiplied RGBA, and `ImageUpdate` diff.

use kode_preview::{HEX_PAGE_BYTES, PagedHexCache, format_hex_page, inspect_bytes};
use kpui::prelude::ImageUpdate;
use kpui::types::ImageKey;

use super::{HEX_WINDOW_ROWS, PreviewSnapshot};

/// Builds a bounded Hex viewer snapshot with byte-order inspector values from `cache`.
pub(super) fn build_hex_snapshot(cache: &mut PagedHexCache, byte_offset: u64) -> PreviewSnapshot {
    let total_bytes = cache.len();
    let page_index = byte_offset / (HEX_PAGE_BYTES as u64);
    let total_pages = total_bytes.div_ceil(HEX_PAGE_BYTES as u64).max(1);
    let (lines, inspector) = cache
        .read_at_offset(byte_offset)
        .ok()
        .flatten()
        .map(|(page, in_page)| {
            let start_row = in_page / 16;
            let formatted: Vec<String> = format_hex_page(page)
                .lines()
                .skip(start_row)
                .take(HEX_WINDOW_ROWS)
                .map(str::to_owned)
                .collect();
            let insp = page.bytes().get(in_page..).and_then(inspect_bytes);
            (formatted, insp)
        })
        .unwrap_or_default();
    PreviewSnapshot::Hex {
        total_bytes,
        offset: byte_offset,
        page_index,
        total_pages,
        lines,
        inspector,
    }
}

/// Converts straight RGBA8 pixels to premultiplied RGBA8 for KPUI's `SpritePool`.
pub(super) fn straight_to_premul_rgba(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    for px in src.chunks_exact(4) {
        let a = u16::from(px[3]);
        out.push(((u16::from(px[0]) * a + 127) / 255) as u8);
        out.push(((u16::from(px[1]) * a + 127) / 255) as u8);
        out.push(((u16::from(px[2]) * a + 127) / 255) as u8);
        out.push(px[3]);
    }
    out
}

/// Returns a concise uppercase label for a decoded raster image format.
pub(super) const fn image_format_label(format: kode_preview::ImageFormat) -> &'static str {
    use kode_preview::ImageFormat;
    match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Gif => "GIF",
        ImageFormat::WebP => "WEBP",
        ImageFormat::Ico => "ICO",
    }
}

/// Diffs previously uploaded `ImageKey` against the desired active preview image.
pub(super) fn diff_image_updates(
    uploaded: &mut Option<ImageKey>,
    desired: Option<(ImageKey, u32, u32, &[u8])>,
) -> Vec<ImageUpdate> {
    let mut updates = Vec::new();
    match (*uploaded, desired) {
        (Some(old), Some((new_key, _, _, _))) if old == new_key => {}
        (Some(old), Some((new_key, w, h, rgba))) => {
            updates.push(ImageUpdate::release(old));
            updates.push(ImageUpdate::upsert(new_key, w, h, rgba.to_vec()));
            *uploaded = Some(new_key);
        }
        (None, Some((new_key, w, h, rgba))) => {
            updates.push(ImageUpdate::upsert(new_key, w, h, rgba.to_vec()));
            *uploaded = Some(new_key);
        }
        (Some(old), None) => {
            updates.push(ImageUpdate::release(old));
            *uploaded = None;
        }
        (None, None) => {}
    }
    updates
}
