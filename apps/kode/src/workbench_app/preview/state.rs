// @author kongweiguang
#![deny(unsafe_code)]

//! Preview state machine, scroll origin lock, bitmap lifecycle, and async ticket fencing.

#[cfg(test)]
use kode_preview::PreviewSyncAnchor;
use kode_preview::SyncLatch;

#[cfg(test)]
use crate::workbench_app::tabs_state::PreviewMode;

pub(crate) use crate::workbench_app::chrome::tokens::{
    IMAGE_PIXEL_GRID_THRESHOLD, IMAGE_ZOOM_MAX, IMAGE_ZOOM_MIN,
};
/// Idle frames (~5s at 60Hz) after which offscreen image bitmaps are released.
#[cfg(test)]
pub(crate) const IMAGE_OFFSCREEN_RELEASE_FRAMES: u64 = 300;
/// Hover dwell delay before unfolding the `220px` Markdown TOC rail.
#[cfg(test)]
pub(crate) const TOC_HOVER_DELAY_MS: u64 = 200;
/// Exact number of pure-icon buttons in the `[Source | Split | Preview]` switcher.
#[cfg(test)]
pub(crate) const PREVIEW_SWITCHER_ICON_COUNT: usize = 3;
/// Minimum editor width supporting side-by-side Split (`2 * 240 + 4` gap).
#[cfg(test)]
pub(crate) const SPLIT_MIN_EDITOR_WIDTH_PX: f32 = 484.0;

/// Active multimodal preview content category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ActivePreviewKind {
    #[default]
    Markdown,
    Image,
    Svg,
    Csv,
    Hex,
}

/// Canvas background selection for transparent raster and SVG previews.
#[allow(dead_code, reason = "Backdrop selector exposes Dark and Light alongside Checkerboard")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ImageBackdrop {
    #[default]
    Checkerboard,
    Dark,
    Light,
}

impl ImageBackdrop {
    /// Returns a concise localized UI label for the image toolbar.
    #[must_use]
    pub(crate) fn label(self) -> String {
        crate::workbench_app::i18n::tr(match self {
            Self::Checkerboard => "editor-preview-backdrop-checker",
            Self::Dark => "editor-preview-backdrop-dark",
            Self::Light => "editor-preview-backdrop-light",
        })
    }
}

/// Origin of the most recent scroll event to prevent bidirectional sync oscillation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollOrigin {
    Source,
    Preview,
}

/// Concrete GPU/CPU draw descriptor emitted for a decoded raster image preview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageDrawOp {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba_bytes: usize,
    pub(crate) zoom: f32,
    pub(crate) fit_mode: bool,
    pub(crate) pan_px: (f32, f32),
    pub(crate) backdrop: ImageBackdrop,
    pub(crate) nearest_neighbor: bool,
    pub(crate) show_pixel_grid: bool,
}

/// Viewport and residency lifecycle state for raster and SVG image previews.
#[derive(Clone, Debug)]
pub(crate) struct ImageViewportState {
    pub(crate) rgba_bytes_resident: usize,
    pub(crate) zoom: f32,
    pub(crate) fit_mode: bool,
    pub(crate) pan_px: (f32, f32),
    pub(crate) backdrop: ImageBackdrop,
    #[cfg(test)]
    pub(crate) last_visible_frame: u64,
    pub(crate) pixel_grid: bool,
    pub(crate) bitmaps_released: bool,
}

impl Default for ImageViewportState {
    fn default() -> Self {
        Self {
            rgba_bytes_resident: 0,
            zoom: 1.0,
            fit_mode: true,
            pan_px: (0.0, 0.0),
            backdrop: ImageBackdrop::Checkerboard,
            #[cfg(test)]
            last_visible_frame: 0,
            pixel_grid: false,
            bitmaps_released: false,
        }
    }
}

impl ImageViewportState {
    /// Clamps zoom to `0.25x..=4.0x` and enables pixel-grid flag when `zoom > 2.0`.
    #[cfg(test)]
    pub(crate) fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_finite() {
            self.zoom = zoom.clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
            self.fit_mode = false;
            self.pixel_grid = self.zoom > IMAGE_PIXEL_GRID_THRESHOLD;
        }
    }

    /// Translates the canvas by `(dx, dy)` in logical pixels.
    pub(crate) fn pan_by(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() && dy.is_finite() {
            self.pan_px.0 += dx;
            self.pan_px.1 += dy;
        }
    }

    /// Marks resident RGBA bytes as released when offscreen or minimized.
    #[cfg(test)]
    pub(crate) fn mark_released(&mut self) {
        self.rgba_bytes_resident = 0;
        self.bitmaps_released = true;
    }
}

/// Structured error / fallback card displayed whenever decoding or validation fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreviewErrorCard {
    pub(crate) code: &'static str,
    pub(crate) reason: String,
    pub(crate) can_open_hex: bool,
    pub(crate) can_view_source: bool,
}

/// Per-tab preview scroll, TOC, and sync-lock handle.
#[derive(Clone, Debug, Default)]
pub(crate) struct PreviewRenderHandle {
    pub(crate) kind: ActivePreviewKind,
    pub(crate) scroll_y: f32,
    pub(crate) scroll_origin_lock: Option<ScrollOrigin>,
    pub(crate) last_source_line: Option<f64>,
    pub(crate) last_sync_latch: Option<SyncLatch>,
    pub(crate) last_sync_origin: Option<ScrollOrigin>,
    pub(crate) source_doc_id: u64,
    pub(crate) source_max_line: u64,
    pub(crate) source_visible_lines: u64,
    pub(crate) viewport_height_px: f32,
    pub(crate) toc_pinned: bool,
    pub(crate) toc_expanded: bool,
    #[cfg(test)]
    pub(crate) toc_hover_timer_ms: Option<u64>,
    pub(crate) copy_feedback_active: bool,
    pub(crate) csv_row_offset: u64,
    pub(crate) csv_filter: String,
    pub(crate) hex_byte_offset: u64,
    #[cfg(test)]
    pub(crate) hex_jump_input: String,
    pub(crate) content_gen: u64,
}

impl PreviewRenderHandle {
    /// Advances the monotonic preview content/scroll generation.
    pub(crate) fn bump_content_gen(&mut self) {
        self.content_gen = self.content_gen.saturating_add(1);
    }

    /// Applies a scroll update from `origin` only if no opposite origin lock blocks it.
    #[cfg(test)]
    pub(crate) fn sync_scroll_with_lock(
        &mut self,
        origin: ScrollOrigin,
        anchors: &[PreviewSyncAnchor],
        target_line_or_y: f32,
    ) -> Option<f32> {
        if let Some(lock) = self.scroll_origin_lock
            && lock != origin
        {
            return None;
        }
        self.scroll_origin_lock = Some(origin);
        match origin {
            ScrollOrigin::Source => {
                let line = if target_line_or_y.is_finite() {
                    target_line_or_y.max(1.0)
                } else {
                    1.0
                };
                let y = kode_preview::interpolate_preview_y(anchors, line as u64);
                let safe_y = if y.is_finite() { y.max(0.0) } else { 0.0 };
                self.last_source_line = Some(f64::from(line));
                self.scroll_y = safe_y;
                Some(safe_y)
            }
            ScrollOrigin::Preview => {
                let safe_y = if target_line_or_y.is_finite() {
                    target_line_or_y.max(0.0)
                } else {
                    0.0
                };
                self.scroll_y = safe_y;
                let line = kode_preview::interpolate_source_line(anchors, self.scroll_y);
                self.last_source_line = Some(line as f64);
                Some(line as f32)
            }
        }
    }

    /// Releases the bidirectional scroll lock after the debounce interval settles.
    pub(crate) fn release_scroll_lock(&mut self) {
        self.scroll_origin_lock = None;
    }

    /// Advances the `200ms` TOC hover dwell timer; expands once elapsed.
    #[cfg(test)]
    pub(crate) fn poll_toc_hover(&mut self, elapsed_ms: u64) {
        if self.toc_pinned {
            self.toc_expanded = true;
            return;
        }
        if let Some(started) = self.toc_hover_timer_ms
            && elapsed_ms.saturating_sub(started) >= TOC_HOVER_DELAY_MS
        {
            self.toc_expanded = true;
        }
    }
}

/// Monotonic ticket tracker ensuring stale background preview decodes are dropped cleanly.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreviewTicketTracker {
    current_gen: u64,
}

#[cfg(test)]
impl PreviewTicketTracker {
    /// Allocates a new generation, invalidating every previous in-flight preview task.
    pub(crate) fn next_ticket(&mut self) -> u64 {
        self.current_gen = self.current_gen.saturating_add(1);
        self.current_gen
    }

    /// Returns `true` only if `ticket_gen` matches the latest requested preview generation.
    #[must_use]
    pub(crate) const fn is_current(self, ticket_gen: u64) -> bool {
        ticket_gen != 0 && ticket_gen == self.current_gen
    }
}

/// Infers the natural preview kind from file extension and optional leading magic bytes.
#[must_use]
pub(crate) fn detect_preview_kind_for_path(path: &str, head_bytes: &[u8]) -> Option<ActivePreviewKind> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".md") || lower.ends_with(".markdown") {
        return Some(ActivePreviewKind::Markdown);
    }
    if lower.ends_with(".svg") {
        return Some(ActivePreviewKind::Svg);
    }
    if [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".ico"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        return Some(ActivePreviewKind::Image);
    }
    if lower.ends_with(".csv") || lower.ends_with(".tsv") {
        return Some(ActivePreviewKind::Csv);
    }
    if head_bytes.contains(&0) {
        return Some(ActivePreviewKind::Hex);
    }
    None
}

/// Returns the default `PreviewMode` for newly opened files (`Split` for `.md`, `Preview` for media/CSV).
#[cfg(test)]
#[must_use]
pub(crate) fn default_mode_for_path(path: &str, editor_width: f32) -> PreviewMode {
    match detect_preview_kind_for_path(path, &[]) {
        Some(ActivePreviewKind::Markdown) => PreviewMode::Split.effective_for_width(editor_width),
        Some(ActivePreviewKind::Image | ActivePreviewKind::Svg | ActivePreviewKind::Csv) => {
            PreviewMode::Preview
        }
        Some(ActivePreviewKind::Hex) | None => PreviewMode::Source,
    }
}
