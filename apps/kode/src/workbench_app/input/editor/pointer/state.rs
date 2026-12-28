// @author kongweiguang
#![deny(unsafe_code)]

//! Self-contained pointer state machine for editor selection, scroll inertia, and capture ownership.

use kode_editor::selection_gesture::EditorPointerSession;
use kpui::prelude::{CaptureRequest, Point, Px};

use super::session;
use crate::workbench_app::messages::WorkbenchState;

/// OS-standard double/triple-click timing threshold in milliseconds.
pub(crate) const DOUBLE_CLICK_MS: u64 = 500;
/// Minimum elapsed interval used before the first continuous edge auto-scroll step.
const EDGE_SCROLL_FIRST_ELAPSED_MS: u64 = 16;

/// Multi-click classification emitted by `PointerSelectionState::register_click`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorClickKind {
    Single,
    Double,
    Triple,
}

impl EditorClickKind {
    /// Converts click classification to `WP-ED-1a` `ClickGranularity`.
    pub(crate) const fn click_count(self) -> u8 {
        match self {
            Self::Single => 1,
            Self::Double => 2,
            Self::Triple => 3,
        }
    }
}

/// Active drag selection granularity preserved for the lifetime of one mouse drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DragMode {
    #[default]
    Caret = 0,
    Word = 1,
    Line = 2,
}

impl DragMode {
    /// Returns the compact discriminant expected by `KodeWorkbench::extend_drag_selection_by_mode`.
    pub(super) const fn code(self) -> u8 {
        self as u8
    }
}

/// Self-contained mouse click, `disjoint + pending` drag, multi-cursor, `f64` scrollbar,
/// edge auto-scroll, and IME safety state machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PointerSelectionState {
    click_count: u8,
    last_click_ms: Option<u64>,
    last_click_pos: Option<Point<Px>>,
    dragging: bool,
    drag_mode: DragMode,
    drag_anchor_range: Option<(u64, u64)>,
    pub(super) pre_drag_snapshot: Option<session::CommittedSelectionSnapshot>,
    pub(super) session: EditorPointerSession,
    pub(crate) secondary_carets: Vec<u64>,
    pub(crate) preferred_x_px: Option<f64>,
    pub(crate) scroll_sub_line_px: f64,
    pub(crate) scrollbar_drag: Option<super::scrollbar::ActiveScrollbarDrag>,
    pub(crate) column_selection: Option<super::mouse_modes::ColumnSelectionState>,
    pub(crate) move_text_drag: Option<super::mouse_modes::MoveTextDragState>,
    pub(crate) inertia: super::wheel_inertia::WheelInertiaState,
    last_edge_scroll_ms: Option<u64>,
    ime_composing: bool,
    /// Active view raw id that owns the current pointer capture, enabling tab-switch cleanup.
    pub(crate) capture_view_raw: Option<u64>,
}

impl PointerSelectionState {
    /// Creates an idle pointer selection state machine.
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns whether a standard drag selection gesture is active.
    pub(crate) const fn is_dragging_any(&self) -> bool {
        self.dragging
    }

    /// Returns whether any pointer gesture currently owns implicit capture.
    pub(crate) const fn has_active_capture(&self) -> bool {
        self.dragging
            || self.scrollbar_drag.is_some()
            || self.column_selection.is_some()
            || self.move_text_drag.is_some()
    }

    /// Returns whether a drag selection gesture is currently active.
    #[cfg(test)]
    pub(crate) const fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Returns the active drag granularity and initial anchor range while dragging.
    pub(crate) const fn active_drag(&self) -> Option<(DragMode, (u64, u64))> {
        if let (true, Some(anchor)) = (self.dragging, self.drag_anchor_range) {
            Some((self.drag_mode, anchor))
        } else {
            None
        }
    }

    /// Returns whether an IME preedit composition session is currently active.
    pub(crate) const fn is_ime_composing(&self) -> bool {
        self.ime_composing
    }

    /// Records IME preedit state changes; beginning composition breaks any click streak.
    pub(crate) fn set_ime_composing(&mut self, composing: bool) {
        self.ime_composing = composing;
        if composing {
            self.reset_click_streak();
        }
    }

    /// Clears the click streak (must be called on any intervening key press, blur, or Escape).
    pub(crate) fn reset_click_streak(&mut self) {
        self.click_count = 0;
        self.last_click_ms = None;
        self.last_click_pos = None;
    }

    /// Clears the sticky vertical pixel goal after horizontal movement or pointer clicks.
    pub(crate) fn reset_preferred_x(&mut self) {
        self.preferred_x_px = None;
    }

    /// Returns whether a pointer press at `(now_ms, pos)` continues the current click chain.
    pub(crate) fn is_within_click_chain(&self, now_ms: u64, pos: Point<Px>) -> bool {
        let max_drift = crate::workbench_app::chrome::tokens::DOUBLE_CLICK_MAX_DRIFT_PX;
        match (self.last_click_ms, self.last_click_pos) {
            (Some(prev_ms), Some(prev_pos)) if self.click_count > 0 => {
                let elapsed = now_ms.saturating_sub(prev_ms);
                let dx = pos.x.0 - prev_pos.x.0;
                let dy = pos.y.0 - prev_pos.y.0;
                elapsed <= DOUBLE_CLICK_MS
                    && dx.is_finite()
                    && dy.is_finite()
                    && (dx * dx + dy * dy) <= max_drift * max_drift
            }
            _ => false,
        }
    }

    /// Classifies a pointer-down event as Single, Double, or Triple click (`<= 500ms`, `<= 4px`).
    pub(crate) fn register_click(&mut self, now_ms: u64, pos: Point<Px>) -> EditorClickKind {
        let within_chain = self.is_within_click_chain(now_ms, pos);
        self.click_count = if within_chain {
            match self.click_count {
                1 => 2,
                2 => 3,
                _ => 1,
            }
        } else {
            1
        };
        self.last_click_ms = Some(now_ms);
        self.last_click_pos = Some(pos);
        match self.click_count {
            2 => EditorClickKind::Double,
            3 => EditorClickKind::Triple,
            _ => EditorClickKind::Single,
        }
    }

    /// Begins a pointer drag capture session for `mode` anchored at `anchor_range`.
    pub(crate) fn begin_drag(
        &mut self,
        mode: DragMode,
        anchor_range: (u64, u64),
    ) -> CaptureRequest {
        self.dragging = true;
        self.drag_mode = mode;
        self.drag_anchor_range = Some(anchor_range);
        self.last_edge_scroll_ms = None;
        CaptureRequest::Start
    }

    /// Ends an active drag capture session and releases pointer capture.
    pub(crate) fn end_drag(&mut self) -> CaptureRequest {
        let was_dragging = self.dragging;
        self.dragging = false;
        self.drag_anchor_range = None;
        self.pre_drag_snapshot = None;
        self.last_edge_scroll_ms = None;
        if !self.has_active_capture() {
            self.capture_view_raw = None;
        }
        session::commit_pending_session(self);
        if was_dragging {
            CaptureRequest::Release
        } else {
            CaptureRequest::Keep
        }
    }

    /// Converges cleanly on Escape, capture loss, focus loss, or click during IME composition.
    pub(crate) fn cancel_on_ime_or_blur(&mut self) -> CaptureRequest {
        self.ime_composing = false;
        self.reset_click_streak();
        self.scrollbar_drag = None;
        self.column_selection = None;
        self.move_text_drag = None;
        self.inertia.cancel();
        self.capture_view_raw = None;
        let _ = self.session.cancel_pending();
        self.end_drag()
    }

    /// Computes elapsed-time fractional edge auto-scroll pixels while dragging past the viewport.
    pub(crate) fn edge_scroll_delta_px(
        &mut self,
        now_ms: u64,
        pointer_y: f32,
        viewport_top: f32,
        viewport_bottom: f32,
        row_h: f32,
    ) -> f64 {
        if !self.dragging
            || !pointer_y.is_finite()
            || !row_h.is_finite()
            || row_h <= 0.0
            || viewport_bottom <= viewport_top
        {
            self.last_edge_scroll_ms = None;
            return 0.0;
        }
        let outside = if pointer_y < viewport_top {
            viewport_top - pointer_y
        } else if pointer_y > viewport_bottom {
            pointer_y - viewport_bottom
        } else {
            self.last_edge_scroll_ms = None;
            return 0.0;
        };
        let elapsed_ms = self
            .last_edge_scroll_ms
            .map_or(EDGE_SCROLL_FIRST_ELAPSED_MS, |prev| {
                now_ms
                    .saturating_sub(prev)
                    .clamp(1, super::mouse_modes::MAX_EDGE_SCROLL_ELAPSED_MS)
            });
        self.last_edge_scroll_ms = Some(now_ms);
        let dir = if pointer_y < viewport_top { -1.0 } else { 1.0 };
        let lines_past = outside / row_h;
        let edge_ramp_px = crate::workbench_app::chrome::tokens::EDGE_SCROLL_MARGIN_PX.max(1.0);
        let ramp = (outside / edge_ramp_px).min(1.0);
        let speed_lps =
            f64::from(super::mouse_modes::drag_scroll_speed_lps(lines_past)) * f64::from(ramp);
        let dt_secs = elapsed_ms as f64 / 1000.0;
        dir * speed_lps * dt_secs * f64::from(row_h)
    }
}

/// Resolves the active drag cursor icon reset and ownership cleanup on view switches.
pub(crate) fn capture_owner_changed(
    state: &WorkbenchState,
    pointer: &PointerSelectionState,
) -> bool {
    let current = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.active_view_id())
        .map(|view| view.raw());
    match (pointer.capture_view_raw, pointer.has_active_capture()) {
        (Some(owner), true) => current != Some(owner),
        _ => false,
    }
}
