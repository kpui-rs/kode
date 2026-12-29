// @author kongweiguang
#![deny(unsafe_code)]

//! Editor split divider drag state enforcing `160 px` minimum panes and double-click `0.5` reset.

use std::time::{Duration, Instant};

use kpui::prelude::{CaptureRequest, Point, Px};

use super::SPLITTER_DOUBLE_CLICK_MS;
use crate::workbench_app::controller::split_groups::{
    DEFAULT_SPLIT_RATIO, MIN_EDITOR_PANE_PX, clamp_ratio_for_min_pane,
};

/// Active drag state for an editor split divider.
#[derive(Clone, Copy, Debug)]
struct ActiveEditorSplitDrag {
    split_id: u32,
    vertical: bool,
    start_point: Point<Px>,
    span_px: f32,
    start_ratio: f32,
    latest_ratio: f32,
    dirty: bool,
}

/// Pure drag state machine managing editor split divider drags and double-click `0.5` resets.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EditorSplitDragState {
    active: Option<ActiveEditorSplitDrag>,
    last_click: Option<(u32, Instant)>,
    pending_reset: Option<(u32, f32)>,
}

impl EditorSplitDragState {
    /// Creates an idle editor split drag state.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            active: None,
            last_click: None,
            pending_reset: None,
        }
    }

    /// Returns the currently dragged editor split ID, if any.
    #[must_use]
    pub(crate) fn active_split(&self) -> Option<u32> {
        self.active.map(|d| d.split_id)
    }

    /// Consumes a pending double-click reset `(split_id, 0.5)`.
    #[must_use]
    pub(crate) fn take_pending_reset(&mut self) -> Option<(u32, f32)> {
        self.pending_reset.take()
    }

    /// Begins dragging `split_id`; a second click within 500ms resets its ratio to `0.5`.
    pub(crate) fn begin_drag(
        &mut self,
        split_id: u32,
        vertical: bool,
        point: Point<Px>,
        span_px: f32,
        current_ratio: f32,
    ) -> CaptureRequest {
        let now = Instant::now();
        let double_click = self.last_click.is_some_and(|(last, at)| {
            last == split_id
                && now.saturating_duration_since(at)
                    <= Duration::from_millis(SPLITTER_DOUBLE_CLICK_MS)
        });
        self.last_click = Some((split_id, now));
        let start_ratio = if double_click {
            self.pending_reset = Some((split_id, DEFAULT_SPLIT_RATIO));
            DEFAULT_SPLIT_RATIO
        } else {
            current_ratio
        };
        self.active = Some(ActiveEditorSplitDrag {
            split_id,
            vertical,
            start_point: point,
            span_px,
            start_ratio,
            latest_ratio: start_ratio,
            dirty: double_click,
        });
        CaptureRequest::Start
    }

    /// Updates the dragged divider ratio enforcing `MIN_EDITOR_PANE_PX` (160 px) on both panes.
    pub(crate) fn update_drag(&mut self, point: Point<Px>) -> Option<(u32, f32)> {
        let drag = self.active.as_mut()?;
        if !point.x.0.is_finite() || !point.y.0.is_finite() || drag.span_px <= 1.0 {
            return None;
        }
        let delta = if drag.vertical {
            point.y.0 - drag.start_point.y.0
        } else {
            point.x.0 - drag.start_point.x.0
        };
        let raw_ratio = drag.start_ratio + delta / drag.span_px;
        let clamped = clamp_ratio_for_min_pane(raw_ratio, drag.span_px, MIN_EDITOR_PANE_PX);
        if (clamped - drag.latest_ratio).abs() < 1e-4 {
            return None;
        }
        drag.latest_ratio = clamped;
        drag.dirty = (clamped - drag.start_ratio).abs() >= 1e-4;
        Some((drag.split_id, clamped))
    }

    /// Ends the active divider drag, releasing capture and returning `(split_id, ratio)` if dirty.
    pub(crate) fn end_drag(&mut self) -> (CaptureRequest, Option<(u32, f32)>) {
        let Some(drag) = self.active.take() else {
            return (CaptureRequest::Keep, None);
        };
        if drag.dirty {
            self.last_click = None;
        }
        (
            CaptureRequest::Release,
            drag.dirty.then_some((drag.split_id, drag.latest_ratio)),
        )
    }

    /// Cancels an active divider drag without committing a ratio change.
    pub(crate) fn cancel_drag(&mut self) -> CaptureRequest {
        self.pending_reset = None;
        if self.active.take().is_some() {
            CaptureRequest::Release
        } else {
            CaptureRequest::Keep
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_split_drag_clamps_to_160px_and_double_click_resets_half() {
        let mut drag = EditorSplitDragState::new();
        assert_eq!(
            drag.begin_drag(0, false, Point::new(Px(400.0), Px(200.0)), 800.0, 0.5),
            CaptureRequest::Start
        );
        assert_eq!(drag.active_split(), Some(0));
        // Dragging far left clamps at 160 / 800 = 0.2.
        let left = drag
            .update_drag(Point::new(Px(0.0), Px(200.0)))
            .unwrap_or_else(|| panic!("expected clamped left update"));
        assert_eq!(left.0, 0);
        assert!((left.1 - 0.2).abs() < 1e-4);
        let (cap, committed) = drag.end_drag();
        assert_eq!(cap, CaptureRequest::Release);
        assert_eq!(committed, Some(left));

        // Double-click resets divider ratio to 0.5 cleanly.
        let _ = drag.begin_drag(0, false, Point::new(Px(160.0), Px(200.0)), 800.0, 0.2);
        let _ = drag.end_drag();
        let _ = drag.begin_drag(0, false, Point::new(Px(160.0), Px(200.0)), 800.0, 0.2);
        assert_eq!(drag.take_pending_reset(), Some((0, 0.5)));
        let _ = drag.cancel_drag();

        // Vertical drag responds along Y axis and clamps so bottom pane stays >= 160 px (440/600).
        let _ = drag.begin_drag(1, true, Point::new(Px(200.0), Px(300.0)), 600.0, 0.5);
        let down = drag
            .update_drag(Point::new(Px(200.0), Px(450.0)))
            .unwrap_or_else(|| panic!("expected vertical update"));
        assert_eq!(down.0, 1);
        assert!((down.1 - (440.0 / 600.0)).abs() < 1e-3);
        assert_eq!(drag.cancel_drag(), CaptureRequest::Release);
    }
}
