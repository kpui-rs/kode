// @author kongweiguang
#![deny(unsafe_code)]

//! Precision `f64` scrollbar thumb geometry, grab-point-preserving drag math,
//! and track-click paging for both vertical and horizontal editor scrollbars.

/// Minimum clickable scrollbar thumb length in logical pixels so million-line
/// files remain easy to grab and drag.
pub const DEFAULT_MIN_THUMB_PX: f64 = 24.0;

/// Physical orientation of an editor scrollbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollbarOrientation {
    Vertical,
    Horizontal,
}

/// Visual sizing parameters governing scrollbar thumb calculation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarConfig {
    /// Minimum thumb extent along the scroll axis (default `24.0 px`).
    pub min_thumb_px: f64,
    /// Padding inset reserved at each end of the track (default `0.0 px`).
    pub track_margin_px: f64,
}

impl Default for ScrollbarConfig {
    fn default() -> Self {
        Self {
            min_thumb_px: DEFAULT_MIN_THUMB_PX,
            track_margin_px: 0.0,
        }
    }
}

/// Computed thumb geometry along one scrollbar track in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarThumb {
    /// Starting offset of the usable track inside the scrollbar container.
    pub track_start_px: f64,
    /// Usable track length after subtracting both margins.
    pub track_len_px: f64,
    /// Offset of the thumb start relative to the scrollbar container origin.
    pub thumb_offset_px: f64,
    /// Rendered length of the thumb along the track axis.
    pub thumb_len_px: f64,
    /// Maximum legal scroll offset represented by the far end of the track.
    pub max_scroll_px: f64,
    /// Free travel distance (`track_len_px - thumb_len_px`).
    pub scrollable_track_px: f64,
}

/// Active thumb drag session capturing the pointer grab offset so dragging
/// never snaps the thumb center onto the cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarDragState {
    /// Distance from `thumb.thumb_offset_px` to the initial pointer coordinate.
    pub grab_offset_px: f64,
    /// Scroll offset at pointer down (retained for cancel/restore).
    pub initial_scroll_px: f64,
}

impl ScrollbarDragState {
    /// Starts a drag session at `pointer_px` against `thumb` and `current_scroll_px`.
    #[must_use]
    pub fn begin(pointer_px: f64, thumb: ScrollbarThumb, current_scroll_px: f64) -> Self {
        let pointer = if pointer_px.is_finite() {
            pointer_px
        } else {
            thumb.thumb_offset_px
        };
        Self {
            grab_offset_px: pointer - thumb.thumb_offset_px,
            initial_scroll_px: if current_scroll_px.is_finite() && current_scroll_px > 0.0 {
                current_scroll_px.min(thumb.max_scroll_px)
            } else {
                0.0
            },
        }
    }
}

/// Action classified when the user clicks along the scrollbar track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackClickOutcome {
    /// Pointer landed inside the thumb itself; begin a drag session instead of paging.
    OnThumb,
    /// Pointer landed before the thumb; scroll backward by one page.
    PageBack(f64),
    /// Pointer landed after the thumb; scroll forward by one page.
    PageForward(f64),
}

/// Computes scrollbar thumb geometry, returning `None` when the content fits
/// entirely inside the viewport or track geometry is degenerate.
#[must_use]
pub fn compute_scrollbar_thumb(
    scroll_offset_px: f64,
    content_extent_px: f64,
    viewport_extent_px: f64,
    max_scroll_px: f64,
    track_len_px: f64,
    config: ScrollbarConfig,
) -> Option<ScrollbarThumb> {
    if !content_extent_px.is_finite()
        || !viewport_extent_px.is_finite()
        || !max_scroll_px.is_finite()
        || !track_len_px.is_finite()
        || max_scroll_px <= 0.0
        || viewport_extent_px <= 0.0
        || content_extent_px <= 0.0
    {
        return None;
    }
    let margin = if config.track_margin_px.is_finite() && config.track_margin_px > 0.0 {
        config.track_margin_px
    } else {
        0.0
    };
    let usable_track = (track_len_px - margin * 2.0).max(0.0);
    if usable_track <= 0.0 {
        return None;
    }
    let min_thumb = if config.min_thumb_px.is_finite() && config.min_thumb_px > 0.0 {
        config.min_thumb_px.min(usable_track)
    } else {
        DEFAULT_MIN_THUMB_PX.min(usable_track)
    };
    let ratio = (viewport_extent_px / content_extent_px).clamp(0.0, 1.0);
    let thumb_len_px = (usable_track * ratio).clamp(min_thumb, usable_track);
    let scrollable_track_px = (usable_track - thumb_len_px).max(0.0);
    let clamped_scroll = if scroll_offset_px.is_finite() {
        scroll_offset_px.clamp(0.0, max_scroll_px)
    } else {
        0.0
    };
    let scroll_fraction = clamped_scroll / max_scroll_px;
    let thumb_offset_px = margin + scroll_fraction * scrollable_track_px;
    Some(ScrollbarThumb {
        track_start_px: margin,
        track_len_px: usable_track,
        thumb_offset_px,
        thumb_len_px,
        max_scroll_px,
        scrollable_track_px,
    })
}

/// Converts a dragged thumb pointer coordinate back into an exact clamped `f64` scroll offset.
#[must_use]
pub fn drag_pointer_to_scroll(
    pointer_px: f64,
    thumb: ScrollbarThumb,
    drag: ScrollbarDragState,
) -> f64 {
    if thumb.scrollable_track_px <= 0.0 || thumb.max_scroll_px <= 0.0 || !pointer_px.is_finite() {
        return drag.initial_scroll_px;
    }
    let desired_start = pointer_px - drag.grab_offset_px;
    let rel = (desired_start - thumb.track_start_px).clamp(0.0, thumb.scrollable_track_px);
    (rel / thumb.scrollable_track_px) * thumb.max_scroll_px
}

/// Classifies a pointer click along the scrollbar track into drag vs. page jump.
#[must_use]
pub fn track_click_to_scroll(
    pointer_px: f64,
    current_scroll_px: f64,
    viewport_extent_px: f64,
    thumb: ScrollbarThumb,
) -> TrackClickOutcome {
    let thumb_end = thumb.thumb_offset_px + thumb.thumb_len_px;
    let page = if viewport_extent_px.is_finite() && viewport_extent_px > 0.0 {
        viewport_extent_px
    } else {
        0.0
    };
    let cur = if current_scroll_px.is_finite() {
        current_scroll_px.clamp(0.0, thumb.max_scroll_px)
    } else {
        0.0
    };
    if pointer_px < thumb.thumb_offset_px {
        TrackClickOutcome::PageBack((cur - page).max(0.0))
    } else if pointer_px > thumb_end {
        TrackClickOutcome::PageForward((cur + page).min(thumb.max_scroll_px))
    } else {
        TrackClickOutcome::OnThumb
    }
}
