// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming multimodal preview router: rich GFM Markdown, real Image/SVG, virtual CSV, and LRU Hex.

mod actions;
mod helpers;
mod local_assets;
pub(crate) mod state;
mod types;

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use kode_preview::{
    CsvQueryView, CsvTableIndex, FileHexSource, HexViewer, PagedHexCache, build_rich_markdown,
    decode_image, detect_csv_delimiter, extract_svg_primitives, parse_markdown, validate_svg,
};

use self::local_assets::LocalMarkdownAssets;
pub(crate) use self::state::{
    ActivePreviewKind, ImageBackdrop, ImageDrawOp, ImageViewportState, PreviewErrorCard,
    PreviewRenderHandle, ScrollOrigin,
};
use self::types::PreviewContent;
pub(crate) use self::types::PreviewSnapshot;

/// Visible row count fetched per window in the virtualized CSV grid.
pub(crate) const CSV_WINDOW_ROWS: usize = 64;
/// Visible 16-byte rows fetched per window in the paged Hex viewer.
pub(crate) const HEX_WINDOW_ROWS: usize = 48;

/// Routes supported preview formats while preserving bounded LRU/bitmap residency.
#[derive(Debug, Default)]
pub(crate) struct PreviewRouter {
    active: Option<PreviewContent>,
    handle: PreviewRenderHandle,
    source_path: Option<std::path::PathBuf>,
    image_gen: u32,
    uploaded_image_key: Option<kpui::types::ImageKey>,
    md_assets: LocalMarkdownAssets,
}

impl PreviewRouter {
    /// Stores the backing file path for recovery actions such as `Open as Hex` and local images.
    pub(crate) fn set_source_path(&mut self, path: std::path::PathBuf) {
        self.source_path = Some(path);
    }

    /// Returns the backing file path of the active non-buffer preview, if any.
    pub(crate) fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    /// Resets image/SVG viewport zoom back to Fit mode and centers pan.
    pub(crate) fn reset_image_fit(&mut self) {
        if let Some(PreviewContent::Image { viewport, .. } | PreviewContent::Svg { viewport, .. }) =
            self.active.as_mut()
        {
            viewport.fit_mode = true;
            viewport.zoom = 1.0;
            viewport.pan_px = (0.0, 0.0);
            viewport.pixel_grid = false;
            self.handle.bump_content_gen();
        }
    }

    /// Parses full Markdown into a structured GFM document while preserving scroll on refreshes.
    pub(crate) fn open_markdown(&mut self, source: &str) -> Result<(), String> {
        let preview =
            parse_markdown(source).map_err(|e| preview_err("editor-err-md-preview-parse", e))?;
        let doc = build_rich_markdown(&preview);
        let max_scroll =
            actions::markdown_max_scroll_px(doc.total_height_px, self.handle.viewport_height_px);
        let was_markdown = self.handle.kind == ActivePreviewKind::Markdown
            && matches!(self.active.as_ref(), Some(PreviewContent::Markdown { .. }));
        let prev_line = if was_markdown {
            self.handle.last_source_line
        } else {
            None
        };
        self.handle.kind = ActivePreviewKind::Markdown;
        self.handle.release_scroll_lock();
        self.handle.last_sync_latch = None;
        self.handle.last_sync_origin = None;
        if let Some(line) = prev_line {
            let max_line = self
                .handle
                .source_max_line
                .max(doc.anchors.last().map_or(1, |a| a.source_line))
                .max(1);
            let screen = self.handle.source_visible_lines.max(1).min(max_line);
            let split = kode_preview::SplitScroll::new(
                &doc.anchors,
                max_line as f64,
                screen as f64,
                max_scroll,
            );
            let next_y = split
                .preview_y_for_source_line(line.max(1.0))
                .clamp(0.0, max_scroll);
            self.handle.scroll_y = next_y;
            self.handle.last_source_line = Some(line.max(1.0));
        } else {
            self.handle.scroll_y = 0.0;
            self.handle.last_source_line = Some(1.0);
        }
        self.md_assets
            .refresh_for_doc(&doc, self.source_path.as_deref());
        let local_images = Arc::new(self.md_assets.raster_map());
        let local_svgs = Arc::new(self.md_assets.svg_map());
        self.active = Some(PreviewContent::Markdown {
            doc: Arc::new(doc),
            local_images,
            local_svgs,
        });
        self.handle.bump_content_gen();
        Ok(())
    }

    /// Builds a streaming CSV query view from caller-owned bytes with delimiter auto-detection.
    #[cfg(test)]
    pub(crate) fn open_csv_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let delim = detect_csv_delimiter(bytes);
        let index = Arc::new(
            CsvTableIndex::new(Arc::<[u8]>::from(bytes), delim)
                .map_err(|e| preview_err("editor-err-csv-index", e))?,
        );
        let view = CsvQueryView::new(index).map_err(|e| preview_err("editor-err-csv-view", e))?;
        self.handle.kind = ActivePreviewKind::Csv;
        self.handle.csv_row_offset = 0;
        self.handle.csv_filter.clear();
        self.active = Some(PreviewContent::Csv(view));
        self.handle.bump_content_gen();
        Ok(())
    }

    /// Indexes a CSV/TSV file through a seek-backed source without loading the complete file.
    pub(crate) fn open_csv_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let mut sample = [0_u8; 4096];
        let delim = File::open(path.as_ref())
            .ok()
            .and_then(|mut f| f.read(&mut sample).ok())
            .map_or(b',', |n| detect_csv_delimiter(&sample[..n]));
        let file = File::open(path.as_ref()).map_err(|e| preview_err("editor-err-csv-open", e))?;
        let index = Arc::new(
            CsvTableIndex::from_file(file, delim)
                .map_err(|e| preview_err("editor-err-csv-index", e))?,
        );
        let view = CsvQueryView::new(index).map_err(|e| preview_err("editor-err-csv-view", e))?;
        self.handle.kind = ActivePreviewKind::Csv;
        self.handle.csv_row_offset = 0;
        self.handle.csv_filter.clear();
        self.active = Some(PreviewContent::Csv(view));
        self.handle.bump_content_gen();
        Ok(())
    }

    /// Opens a seek-backed Hex viewer wrapped in a strict `<= 4`-page (`256 KiB`) LRU cache.
    pub(crate) fn open_hex_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let source = FileHexSource::open(path.as_ref())
            .map_err(|error| format!("hex preview file could not open: {error}"))?;
        let viewer = HexViewer::new(Arc::new(source))
            .map_err(|error| format!("hex preview source failed: {error}"))?;
        self.handle.kind = ActivePreviewKind::Hex;
        self.handle.hex_byte_offset = 0;
        self.active = Some(PreviewContent::Hex(std::sync::Mutex::new(
            PagedHexCache::new(viewer),
        )));
        self.handle.bump_content_gen();
        Ok(())
    }

    /// Creates a sparse byte source so tests can verify multi-page LRU seeking without big allocations.
    #[cfg(test)]
    pub(crate) fn open_hex_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut source = kode_preview::SparseHexSource::new(bytes.len() as u64, 0);
        source
            .write_at(0, bytes)
            .map_err(|error| format!("hex preview fixture write failed: {error}"))?;
        let viewer = HexViewer::new(Arc::new(source))
            .map_err(|error| format!("hex preview source failed: {error}"))?;
        self.handle.kind = ActivePreviewKind::Hex;
        self.handle.hex_byte_offset = 0;
        self.active = Some(PreviewContent::Hex(std::sync::Mutex::new(
            PagedHexCache::new(viewer),
        )));
        self.handle.bump_content_gen();
        Ok(())
    }

    /// Decodes raster image pixels only after pre-allocation budget checks succeed.
    pub(crate) fn open_image(&mut self, bytes: &[u8]) -> Result<(), String> {
        let decoded = match decode_image(bytes) {
            Ok(img) => img,
            Err(error) => {
                let card = PreviewErrorCard {
                    code: "ImageDecodeError",
                    reason: error.to_string(),
                    can_open_hex: true,
                    can_view_source: false,
                };
                self.active = Some(PreviewContent::Error(card));
                return Err(format!("image preview decode failed: {error}"));
            }
        };
        let premul = helpers::straight_to_premul_rgba(&decoded.rgba);
        self.image_gen = self.image_gen.wrapping_add(1).max(1);
        let key = kpui::types::ImageKey::new(
            kpui::types::AssetKey::from_content(&premul),
            kpui::types::ScopeId::from_raw(1),
            decoded.width,
            decoded.height,
            kpui::types::BitmapFormat::Rgba8Premul,
            self.image_gen,
        );
        let viewport = ImageViewportState {
            rgba_bytes_resident: premul.len(),
            ..ImageViewportState::default()
        };
        self.handle.kind = ActivePreviewKind::Image;
        self.handle.bump_content_gen();
        self.active = Some(PreviewContent::Image {
            width: decoded.width,
            height: decoded.height,
            format: decoded.format,
            decoded: Some(decoded),
            premul_rgba: Some(premul),
            image_key: Some(key),
            viewport,
        });
        Ok(())
    }

    /// Returns incremental `ImageUpdate` commands syncing active image and Markdown sprites.
    pub(crate) fn drain_image_updates(&mut self) -> Vec<kpui::prelude::ImageUpdate> {
        let desired = match self.active.as_ref() {
            Some(PreviewContent::Image {
                image_key: Some(key),
                premul_rgba: Some(rgba),
                width,
                height,
                viewport,
                ..
            }) if !viewport.bitmaps_released => Some((*key, *width, *height, rgba.as_slice())),
            _ => None,
        };
        let mut updates = helpers::diff_image_updates(&mut self.uploaded_image_key, desired);
        updates.extend(self.md_assets.drain_updates());
        updates
    }

    /// Validates and extracts bounded SVG primitives; rejects scripts, entities, and oversized files.
    #[cfg_attr(not(test), allow(dead_code, reason = "Wired by SVG file preview router"))]
    pub(crate) fn open_svg(&mut self, svg: &str) -> Result<(), String> {
        let validation = match validate_svg(svg) {
            Ok(v) => v,
            Err(error) => {
                let card = PreviewErrorCard {
                    code: "InvalidSvg",
                    reason: error.to_string(),
                    can_open_hex: true,
                    can_view_source: true,
                };
                self.active = Some(PreviewContent::Error(card));
                return Err(preview_err("editor-err-svg-validate", error));
            }
        };
        let primitives = extract_svg_primitives(svg).unwrap_or_default();
        self.handle.kind = ActivePreviewKind::Svg;
        self.handle.bump_content_gen();
        self.active = Some(PreviewContent::Svg {
            validation,
            primitives,
            viewport: ImageViewportState::default(),
        });
        Ok(())
    }

    /// Clears the active preview tab and drops resident bitmaps / LRU pages immediately.
    pub(crate) fn clear(&mut self) {
        self.active = None;
        self.source_path = None;
        self.md_assets.clear();
        self.handle.last_source_line = None;
        self.handle.last_sync_latch = None;
        self.handle.last_sync_origin = None;
        self.handle.release_scroll_lock();
        self.handle.bump_content_gen();
    }

    /// Releases decoded RGBA bitmaps when an image tab is offscreen longer than `max_idle_frames`.
    #[cfg(test)]
    pub(crate) fn release_offscreen_bitmaps(
        &mut self,
        current_frame: u64,
        max_idle_frames: u64,
    ) -> bool {
        if let Some(PreviewContent::Image {
            decoded,
            premul_rgba,
            image_key,
            viewport,
            ..
        }) = self.active.as_mut()
            && !viewport.bitmaps_released
            && current_frame.saturating_sub(viewport.last_visible_frame) >= max_idle_frames
        {
            *decoded = None;
            *premul_rgba = None;
            *image_key = None;
            viewport.mark_released();
            return true;
        }
        false
    }

    /// Returns resident decoded RGBA byte count for memory hygiene assertions.
    #[cfg(test)]
    pub(crate) fn resident_image_bytes(&self) -> usize {
        match self.active.as_ref() {
            Some(PreviewContent::Image { viewport, .. }) => viewport.rgba_bytes_resident,
            _ => 0,
        }
    }

    /// Routes a vertical wheel step to the active preview kind with scroll-origin lock tracking.
    pub(crate) fn scroll_vertical(&mut self, delta_lines: i64) -> bool {
        let changed = match self.active.as_mut() {
            Some(PreviewContent::Markdown { doc, .. }) => {
                let before = if self.handle.scroll_y.is_finite() {
                    self.handle.scroll_y
                } else {
                    0.0
                };
                let max_scroll = actions::markdown_max_scroll_px(
                    doc.total_height_px,
                    self.handle.viewport_height_px,
                );
                let raw_next = before + delta_lines as f32 * 36.0;
                if !raw_next.is_finite() {
                    self.handle.release_scroll_lock();
                    return false;
                }
                let next_y = raw_next.clamp(0.0, max_scroll);
                let max_line = self
                    .handle
                    .source_max_line
                    .max(doc.anchors.last().map_or(1, |a| a.source_line))
                    .max(1);
                let screen = self.handle.source_visible_lines.max(1).min(max_line);
                let split = kode_preview::SplitScroll::new(
                    &doc.anchors,
                    max_line as f64,
                    screen as f64,
                    max_scroll,
                );
                let line = split
                    .source_line_for_preview_y(next_y)
                    .clamp(1.0, max_line as f64);
                self.handle.scroll_y = next_y;
                self.handle.last_source_line = Some(line);
                self.handle.last_sync_latch = Some(kode_preview::SyncLatch::from_state(
                    self.handle.source_doc_id,
                    line,
                    max_scroll,
                ));
                self.handle.last_sync_origin = Some(ScrollOrigin::Preview);
                self.handle.release_scroll_lock();
                (next_y - before).abs() > 0.01
            }
            Some(PreviewContent::Csv(view)) => {
                let before = self.handle.csv_row_offset;
                let max_row = view.visible_row_count().saturating_sub(1);
                let next = if delta_lines >= 0 {
                    before.saturating_add(delta_lines as u64).min(max_row)
                } else {
                    before.saturating_sub(delta_lines.unsigned_abs())
                };
                self.handle.csv_row_offset = next;
                next != before
            }
            Some(PreviewContent::Hex(cache_lock)) => {
                let len = cache_lock.get_mut().unwrap_or_else(|e| e.into_inner()).len();
                let (before, step) = (
                    self.handle.hex_byte_offset,
                    delta_lines.unsigned_abs().saturating_mul(16),
                );
                let next = if delta_lines >= 0 {
                    before.saturating_add(step).min(len.saturating_sub(16))
                } else {
                    before.saturating_sub(step)
                };
                self.handle.hex_byte_offset = next;
                next != before
            }
            Some(PreviewContent::Image { viewport, .. } | PreviewContent::Svg { viewport, .. }) => {
                let before = viewport.pan_px.1;
                viewport.pan_by(0.0, -(delta_lines as f32 * 24.0));
                (viewport.pan_px.1 - before).abs() > 0.01
            }
            Some(PreviewContent::Error(_)) | None => false,
        };
        if changed {
            self.handle.bump_content_gen();
        }
        changed
    }

    /// Adjusts raster or SVG zoom factor, clamping strictly to `0.25x..=4.0x`.
    #[cfg(test)]
    pub(crate) fn zoom_image(&mut self, zoom: f32) -> bool {
        if let Some(PreviewContent::Image { viewport, .. } | PreviewContent::Svg { viewport, .. }) =
            self.active.as_mut()
        {
            viewport.set_zoom(zoom);
            self.handle.bump_content_gen();
            return true;
        }
        false
    }

    /// Jumps the active Hex preview to a decimal or `0x`-hex byte offset.
    #[cfg(test)]
    pub(crate) fn jump_hex_offset(&mut self, input: &str) -> bool {
        let Some(target) = kode_preview::parse_hex_offset(input) else {
            return false;
        };
        if let Some(PreviewContent::Hex(cache_lock)) = self.active.as_ref() {
            let len = cache_lock.lock().unwrap_or_else(|e| e.into_inner()).len();
            self.handle.hex_byte_offset = target.min(len.saturating_sub(1));
            self.handle.hex_jump_input = input.to_owned();
            self.handle.bump_content_gen();
            return true;
        }
        false
    }

    /// Returns whether any preview payload is currently loaded without cloning it.
    pub(crate) const fn has_snapshot(&self) -> bool {
        self.active.is_some()
    }

    /// Projects a snapshot for the active preview tab without deep-cloning Markdown docs.
    pub(crate) fn snapshot(&self) -> Option<PreviewSnapshot> {
        self.active.as_ref().map(|c| types::snapshot_from_content(c, &self.handle))
    }

    /// Returns the monotonic generation bumped on preview content or scroll transitions.
    pub(crate) const fn content_gen(&self) -> u64 {
        self.handle.content_gen
    }

    /// Returns the active tab's stable product label for chrome and semantic inspection.
    pub(crate) fn active_label(&self) -> &'static str {
        match self.active.as_ref() {
            Some(PreviewContent::Markdown { .. }) => "Markdown Preview",
            Some(PreviewContent::Csv(_)) => "CSV Preview",
            Some(PreviewContent::Hex(_)) => "Hex Preview",
            Some(PreviewContent::Image { .. }) => "Image Preview",
            Some(PreviewContent::Svg { .. }) => "SVG Preview",
            Some(PreviewContent::Error(_)) => "Preview Error",
            None => "No Preview",
        }
    }

    /// Reports retained domain item counts without exposing preview payloads.
    pub(crate) fn retained_items(&self) -> usize {
        match self.active.as_ref() {
            Some(PreviewContent::Markdown { doc, .. }) => doc.blocks.len(),
            Some(PreviewContent::Csv(view)) => {
                usize::try_from(view.visible_row_count()).unwrap_or(usize::MAX)
            }
            Some(PreviewContent::Hex(cache_lock)) => {
                usize::from(!cache_lock.lock().unwrap_or_else(|e| e.into_inner()).is_empty())
            }
            Some(PreviewContent::Image { width, height, .. }) => {
                usize::from(*width > 0 && *height > 0)
            }
            Some(PreviewContent::Svg { primitives, .. }) => primitives.len(),
            Some(PreviewContent::Error(_)) => 1,
            None => 0,
        }
    }
}

fn preview_err(key: &str, err: impl std::fmt::Display) -> String {
    let msg = err.to_string();
    crate::workbench_app::i18n::tr_args(key, &[("err", kode_core::i18n::ArgValue::Str(&msg))])
}

#[cfg(test)]
#[path = "preview/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "preview/render_tests.rs"]
mod render_tests;
