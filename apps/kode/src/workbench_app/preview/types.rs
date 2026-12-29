// @author kongweiguang
#![deny(unsafe_code)]

//! Multimodal preview snapshot and active content payload types.

use std::collections::BTreeMap;
use std::sync::Arc;

use kode_preview::{
    CsvQueryView, DecodedImage, HexByteInspection, ImageFormat, PagedHexCache, RichMarkdownDoc,
    SvgPrimitive, SvgValidation,
};

use super::state::{ImageBackdrop, ImageDrawOp, ImageViewportState, PreviewErrorCard};

/// Read-only view snapshot emitted by the center preview surface (no 128/64/32 hard caps).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PreviewSnapshot {
    Markdown {
        doc: Arc<RichMarkdownDoc>,
        scroll_y: f32,
        active_toc: Option<usize>,
        toc_expanded: bool,
        toc_pinned: bool,
        copy_feedback_active: bool,
        local_images: Arc<BTreeMap<String, kpui::types::ImageKey>>,
        local_svgs: Arc<BTreeMap<String, SvgValidation>>,
    },
    Csv {
        row_count: u64,
        row_offset: u64,
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
        filter: String,
    },
    Hex {
        total_bytes: u64,
        offset: u64,
        page_index: u64,
        total_pages: u64,
        lines: Vec<String>,
        inspector: Option<HexByteInspection>,
    },
    Image {
        draw_op: ImageDrawOp,
        image_key: Option<kpui::types::ImageKey>,
        format: &'static str,
        bitmaps_released: bool,
    },
    Svg {
        validation: SvgValidation,
        primitive_count: usize,
        zoom: f32,
        backdrop: ImageBackdrop,
    },
    Error(PreviewErrorCard),
}

/// Active preview tab payload; large tabular and hexadecimal data stays paged by its source.
#[derive(Debug)]
pub(super) enum PreviewContent {
    Markdown {
        doc: Arc<RichMarkdownDoc>,
        local_images: Arc<BTreeMap<String, kpui::types::ImageKey>>,
        local_svgs: Arc<BTreeMap<String, SvgValidation>>,
    },
    Csv(CsvQueryView),
    Hex(std::sync::Mutex<PagedHexCache>),
    Image {
        #[cfg_attr(
            not(test),
            allow(dead_code, reason = "Retained for offscreen bitmap residency release")
        )]
        decoded: Option<DecodedImage>,
        premul_rgba: Option<Vec<u8>>,
        image_key: Option<kpui::types::ImageKey>,
        width: u32,
        height: u32,
        format: ImageFormat,
        viewport: ImageViewportState,
    },
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Constructed by open_svg for SVG preview routing")
    )]
    Svg {
        validation: SvgValidation,
        primitives: Vec<SvgPrimitive>,
        viewport: ImageViewportState,
    },
    Error(PreviewErrorCard),
}

/// Builds a lightweight read-only snapshot from the active preview payload and handle.
pub(super) fn snapshot_from_content(
    content: &PreviewContent,
    handle: &super::state::PreviewRenderHandle,
) -> PreviewSnapshot {
    match content {
        PreviewContent::Markdown {
            doc,
            local_images,
            local_svgs,
        } => PreviewSnapshot::Markdown {
            active_toc: kode_preview::active_toc_index(&doc.toc, handle.scroll_y),
            doc: Arc::clone(doc),
            scroll_y: handle.scroll_y,
            toc_expanded: handle.toc_expanded,
            toc_pinned: handle.toc_pinned,
            copy_feedback_active: handle.copy_feedback_active,
            local_images: Arc::clone(local_images),
            local_svgs: Arc::clone(local_svgs),
        },
        PreviewContent::Csv(view) => {
            let rows = view
                .visible_window(handle.csv_row_offset, super::CSV_WINDOW_ROWS)
                .unwrap_or_default();
            PreviewSnapshot::Csv {
                row_count: view.visible_row_count(),
                row_offset: handle.csv_row_offset,
                headers: view.headers().to_vec(),
                rows,
                filter: view.filter().to_owned(),
            }
        }
        PreviewContent::Hex(cache_lock) => {
            let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            super::helpers::build_hex_snapshot(&mut cache, handle.hex_byte_offset)
        }
        PreviewContent::Image {
            width,
            height,
            format,
            image_key,
            viewport,
            ..
        } => PreviewSnapshot::Image {
            draw_op: ImageDrawOp {
                width: *width,
                height: *height,
                rgba_bytes: viewport.rgba_bytes_resident,
                zoom: viewport.zoom,
                fit_mode: viewport.fit_mode,
                pan_px: viewport.pan_px,
                backdrop: viewport.backdrop,
                nearest_neighbor: viewport.zoom > super::state::IMAGE_PIXEL_GRID_THRESHOLD,
                show_pixel_grid: viewport.pixel_grid,
            },
            image_key: *image_key,
            format: super::helpers::image_format_label(*format),
            bitmaps_released: viewport.bitmaps_released,
        },
        PreviewContent::Svg {
            validation,
            primitives,
            viewport,
        } => PreviewSnapshot::Svg {
            validation: *validation,
            primitive_count: primitives.len(),
            zoom: viewport.zoom,
            backdrop: viewport.backdrop,
        },
        PreviewContent::Error(card) => PreviewSnapshot::Error(card.clone()),
    }
}
