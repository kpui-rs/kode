// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive splitter handles, committed-bounds hit testing, drag state machine, and overrides.

#[cfg(test)]
mod editor_split;
mod styles;

pub(crate) use self::styles::SplitterStyles;

use std::time::{Duration, Instant};

use kpui::prelude::{
    CaptureRequest, EventCtx, LayoutOverride, LayoutOverrideFlags, LocalNodeKey, NodeKey, Point,
    Px, Rect,
};

use crate::workbench_app::layout_prefs::{
    DOCK_SPLITTER_GAP_PX, GIT_LOG_RAIL_PX, MAX_BOTTOM_DRAWER_HEIGHT_PX, MAX_GIT_DETAILS_WIDTH_PX,
    MAX_GIT_REFS_WIDTH_PX, MAX_LEFT_DOCK_WIDTH_PX, MAX_RIGHT_DOCK_WIDTH_PX,
    MIN_BOTTOM_DRAWER_HEIGHT_PX, MIN_CENTER_EDITOR_WIDTH_PX, MIN_GIT_DETAILS_WIDTH_PX,
    MIN_GIT_GRAPH_WIDTH_PX, MIN_GIT_REFS_WIDTH_PX, MIN_LEFT_DOCK_WIDTH_PX, MIN_RIGHT_DOCK_WIDTH_PX,
    PersistedLayoutPrefs,
};
use crate::workbench_app::shell_state::{
    EDITOR_LINE_HEIGHT_PX, EDITOR_SURFACE_PAD_BOTTOM_PX, EDITOR_SURFACE_PAD_TOP_PX,
    SideDockVisibility,
};

pub(crate) use crate::workbench_app::chrome::tokens::{
    MIN_EDITOR_LINES, SPLITTER_GRAB_SLOP_PX, SPLITTER_HIT_PX, SPLITTER_LINE_PX,
};

/// Generous invisible splitter hit-zone half-width; catches pointer events before siblings.
const SPLITTER_EFFECTIVE_HIT_SLOP_PX: f32 = SPLITTER_GRAB_SLOP_PX + 2.0;
/// Maximum interval between two splitter presses that counts as a double-click reset.
const SPLITTER_DOUBLE_CLICK_MS: u64 = 500;

/// Resizable pane boundary owned by the workbench splitter controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SplitterId {
    LeftDock,
    RightDock,
    BottomDrawer,
    GitRefs,
    GitDetails,
    /// Editor split divider (`0` for the root split, `1+` for nested splits).
    EditorSplit(u32),
}

impl SplitterId {
    /// Fixed chrome splitter boundaries in deterministic hit-testing order.
    pub(crate) const ALL: [Self; 6] = [
        Self::LeftDock,
        Self::RightDock,
        Self::BottomDrawer,
        Self::GitRefs,
        Self::GitDetails,
        Self::EditorSplit(0),
    ];

    /// Compact integer code for node-level event route payloads.
    #[must_use]
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::LeftDock => 0,
            Self::RightDock => 1,
            Self::BottomDrawer => 2,
            Self::GitRefs => 3,
            Self::GitDetails => 4,
            Self::EditorSplit(id) => 100 + id as u64,
        }
    }

    /// Returns the stable semantic `NodeKey` identifying this splitter handle.
    #[must_use]
    pub(crate) const fn key(self) -> NodeKey {
        match self {
            Self::LeftDock => NodeKey::from_str("kode/splitter/left-dock"),
            Self::RightDock => NodeKey::from_str("kode/splitter/right-dock"),
            Self::BottomDrawer => NodeKey::from_str("kode/splitter/bottom-drawer"),
            Self::GitRefs => NodeKey::from_str("kode/splitter/git-refs"),
            Self::GitDetails => NodeKey::from_str("kode/splitter/git-details"),
            Self::EditorSplit(0) => NodeKey::from_str("kode/editor/split-divider"),
            Self::EditorSplit(id) => {
                NodeKey::from_str("kode/editor/split-divider").child(id as u64)
            }
        }
    }
}

/// Real committed container dimensions driving splitter drag clamps without chrome constants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SplitterDragConstraints {
    pub(crate) body_width: f32,
    pub(crate) workbench_height: f32,
    pub(crate) git_body_width: f32,
    pub(crate) viewport_width: f32,
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    pub(crate) git_refs_visible: bool,
    pub(crate) git_details_visible: bool,
}

/// Active splitter drag anchor stored relative to the initial pointer-down position.
#[derive(Clone, Copy, Debug)]
struct ActiveSplitterDrag {
    id: SplitterId,
    start_point: Point<Px>,
    start_prefs: PersistedLayoutPrefs,
    latest_prefs: PersistedLayoutPrefs,
    dirty: bool,
    reset_defaults: bool,
}

/// Pure drag state machine managing committed-node hit testing, capture, clamping, and commit.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SplitterDragState {
    active: Option<ActiveSplitterDrag>,
    last_click: Option<(SplitterId, Instant)>,
    pending_reset: Option<PersistedLayoutPrefs>,
}

impl SplitterDragState {
    /// Creates an idle splitter drag state.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            active: None,
            last_click: None,
            pending_reset: None,
        }
    }

    /// Returns the currently dragged splitter boundary, if any.
    #[must_use]
    pub(crate) fn active_drag(&self) -> Option<SplitterId> {
        self.active.map(|drag| drag.id)
    }

    /// Consumes a pending default-size reset discovered on a double-click press.
    #[must_use]
    pub(crate) fn take_pending_reset(&mut self) -> Option<PersistedLayoutPrefs> {
        self.pending_reset.take()
    }

    /// Hit-tests all committed splitter handle nodes directly against KPUI's layout bounds.
    #[must_use]
    pub(crate) fn hit_test_committed(point: Point<Px>, ctx: &EventCtx<'_>) -> Option<SplitterId> {
        if !point.x.0.is_finite() || !point.y.0.is_finite() {
            return None;
        }
        SplitterId::ALL.into_iter().find(|id| {
            ctx.node_bounds(LocalNodeKey::semantic(id.key()))
                .is_some_and(|rect| rect_contains_with_slop(rect, *id, point))
        })
    }

    /// Captures the pointer and records the anchor prefs when starting a splitter drag.
    ///
    /// A second press on the same boundary within the OS double-click interval resets only that
    /// boundary to its default size while preserving every other layout preference.
    pub(crate) fn begin_drag(
        &mut self,
        id: SplitterId,
        point: Point<Px>,
        prefs: PersistedLayoutPrefs,
    ) -> CaptureRequest {
        let sanitized = prefs.sanitized();
        let now = Instant::now();
        let double_click = self.last_click.is_some_and(|(last_id, at)| {
            last_id == id
                && now.saturating_duration_since(at)
                    <= Duration::from_millis(SPLITTER_DOUBLE_CLICK_MS)
        });
        self.last_click = Some((id, now));
        let (start, reset_defaults) = if double_click {
            let reset = default_prefs_for_splitter(id, sanitized);
            self.pending_reset = Some(reset);
            (reset, true)
        } else {
            (sanitized, false)
        };
        self.active = Some(ActiveSplitterDrag {
            id,
            start_point: point,
            start_prefs: start,
            latest_prefs: start,
            dirty: reset_defaults && start != sanitized,
            reset_defaults,
        });
        CaptureRequest::Start
    }

    /// Recomputes clamped layout preferences from the pointer-down anchor without drift.
    pub(crate) fn update_drag_with_constraints(
        &mut self,
        point: Point<Px>,
        constraints: &SplitterDragConstraints,
        prefs: &PersistedLayoutPrefs,
    ) -> Option<PersistedLayoutPrefs> {
        let drag = self.active.as_mut()?;
        if !point.x.0.is_finite()
            || !point.y.0.is_finite()
            || !constraints.body_width.is_finite()
            || !constraints.workbench_height.is_finite()
        {
            return None;
        }
        let dx = point.x.0 - drag.start_point.x.0;
        let dy = point.y.0 - drag.start_point.y.0;
        let next = apply_drag_delta(drag.id, drag.start_prefs, dx, dy, constraints);
        if prefs_nearly_equal(next, *prefs) {
            return None;
        }
        drag.latest_prefs = next;
        drag.dirty = !prefs_nearly_equal(next, drag.start_prefs) || drag.reset_defaults;
        Some(next)
    }

    /// Ends the active drag, releasing pointer capture and returning prefs only if changed.
    pub(crate) fn end_drag(&mut self) -> (CaptureRequest, Option<PersistedLayoutPrefs>) {
        let Some(drag) = self.active.take() else {
            return (CaptureRequest::Keep, None);
        };
        if drag.dirty || drag.reset_defaults {
            self.last_click = None;
        }
        let to_persist = drag.dirty.then_some(drag.latest_prefs);
        (CaptureRequest::Release, to_persist)
    }

    /// Cancels an active drag without requesting JSONC persistence.
    pub(crate) fn cancel_drag(&mut self) -> CaptureRequest {
        self.pending_reset = None;
        if self.active.take().is_some() {
            CaptureRequest::Release
        } else {
            CaptureRequest::Keep
        }
    }
}

/// Applies pointer delta from the initial anchor while protecting opposite open panes.
fn apply_drag_delta(
    id: SplitterId,
    start: PersistedLayoutPrefs,
    dx: f32,
    dy: f32,
    constraints: &SplitterDragConstraints,
) -> PersistedLayoutPrefs {
    let mut next = start;
    let body = constraints.body_width.max(0.0);
    let git_body = (constraints.git_body_width - GIT_LOG_RAIL_PX).max(0.0);
    let docks = crate::workbench_app::shell_state::effective_side_docks(
        constraints.viewport_width,
        SideDockVisibility {
            left: constraints.left_open,
            right: constraints.right_open,
        },
    );
    match id {
        SplitterId::LeftDock => {
            let right_reserve = if docks.right {
                MIN_RIGHT_DOCK_WIDTH_PX + 16.0
            } else {
                0.0
            };
            let max_w = (body - 12.0 - 16.0 - MIN_CENTER_EDITOR_WIDTH_PX - right_reserve)
                .clamp(0.0, MAX_LEFT_DOCK_WIDTH_PX);
            let min_w = MIN_LEFT_DOCK_WIDTH_PX.min(max_w);
            next.left_dock_width_px = (start.left_dock_width_px + dx).clamp(min_w, max_w).round();
        }
        SplitterId::RightDock => {
            let left_reserve = if docks.left {
                MIN_LEFT_DOCK_WIDTH_PX + 16.0
            } else {
                0.0
            };
            let max_w = (body - 12.0 - 16.0 - MIN_CENTER_EDITOR_WIDTH_PX - left_reserve)
                .clamp(0.0, MAX_RIGHT_DOCK_WIDTH_PX);
            let min_w = MIN_RIGHT_DOCK_WIDTH_PX.min(max_w);
            next.right_dock_width_px = (start.right_dock_width_px - dx).clamp(min_w, max_w).round();
        }
        SplitterId::BottomDrawer => {
            let upper_reserve = EDITOR_SURFACE_PAD_TOP_PX
                + EDITOR_SURFACE_PAD_BOTTOM_PX
                + MIN_EDITOR_LINES * EDITOR_LINE_HEIGHT_PX;
            let max_h = (constraints.workbench_height - upper_reserve)
                .clamp(MIN_BOTTOM_DRAWER_HEIGHT_PX, MAX_BOTTOM_DRAWER_HEIGHT_PX);
            next.bottom_drawer_height_px = (start.bottom_drawer_height_px - dy)
                .clamp(MIN_BOTTOM_DRAWER_HEIGHT_PX, max_h)
                .round();
        }
        SplitterId::GitRefs => {
            let details_reserve = if constraints.git_details_visible {
                MIN_GIT_DETAILS_WIDTH_PX + DOCK_SPLITTER_GAP_PX
            } else {
                0.0
            };
            let max_w =
                (git_body - MIN_GIT_GRAPH_WIDTH_PX - DOCK_SPLITTER_GAP_PX - details_reserve)
                    .clamp(0.0, MAX_GIT_REFS_WIDTH_PX);
            let min_w = MIN_GIT_REFS_WIDTH_PX.min(max_w);
            next.git_refs_width_px = (start.git_refs_width_px + dx).clamp(min_w, max_w).round();
        }
        SplitterId::GitDetails => {
            let refs_reserve = if constraints.git_refs_visible {
                MIN_GIT_REFS_WIDTH_PX + DOCK_SPLITTER_GAP_PX
            } else {
                0.0
            };
            let max_w = (git_body - MIN_GIT_GRAPH_WIDTH_PX - DOCK_SPLITTER_GAP_PX - refs_reserve)
                .clamp(0.0, MAX_GIT_DETAILS_WIDTH_PX);
            let min_w = MIN_GIT_DETAILS_WIDTH_PX.min(max_w);
            next.git_details_width_px = (start.git_details_width_px - dx)
                .clamp(min_w, max_w)
                .round();
        }
        SplitterId::EditorSplit(_) => {}
    }
    next
}

/// Checks whether two preference snapshots agree within sub-pixel noise.
fn prefs_nearly_equal(a: PersistedLayoutPrefs, b: PersistedLayoutPrefs) -> bool {
    (a.left_dock_width_px - b.left_dock_width_px).abs() < 0.01
        && (a.right_dock_width_px - b.right_dock_width_px).abs() < 0.01
        && (a.bottom_drawer_height_px - b.bottom_drawer_height_px).abs() < 0.01
        && (a.git_refs_width_px - b.git_refs_width_px).abs() < 0.01
        && (a.git_details_width_px - b.git_details_width_px).abs() < 0.01
}

/// Builds a checked `FIXED_W` layout override for dynamic dock or Git pane widths.
#[must_use]
pub(crate) fn layout_override_fixed_w(px: f32) -> Option<LayoutOverride> {
    if !px.is_finite() || px < 0.0 {
        return None;
    }
    LayoutOverride::new_checked(px, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W).ok()
}

/// Builds a checked `FIXED_H` layout override for dynamic bottom drawer heights.
#[must_use]
pub(crate) fn layout_override_fixed_h(px: f32) -> Option<LayoutOverride> {
    if !px.is_finite() || px < 0.0 {
        return None;
    }
    LayoutOverride::new_checked(0.0, px, 0.0, 0.0, LayoutOverrideFlags::FIXED_H).ok()
}

fn rect_contains_with_slop(rect: Rect<Px>, id: SplitterId, point: Point<Px>) -> bool {
    let (slop_x, slop_y) = match id {
        SplitterId::BottomDrawer => (0.0, SPLITTER_EFFECTIVE_HIT_SLOP_PX),
        SplitterId::LeftDock
        | SplitterId::RightDock
        | SplitterId::GitRefs
        | SplitterId::GitDetails => (SPLITTER_EFFECTIVE_HIT_SLOP_PX, 0.0),
        SplitterId::EditorSplit(_) => {
            if rect.size.width.0 > rect.size.height.0 {
                (0.0, SPLITTER_EFFECTIVE_HIT_SLOP_PX)
            } else {
                (SPLITTER_EFFECTIVE_HIT_SLOP_PX, 0.0)
            }
        }
    };
    point.x.0 >= rect.origin.x.0 - slop_x
        && point.x.0 < rect.origin.x.0 + rect.size.width.0 + slop_x
        && point.y.0 >= rect.origin.y.0 - slop_y
        && point.y.0 < rect.origin.y.0 + rect.size.height.0 + slop_y
}

/// Replaces only the dragged splitter's dimension with its persistent default.
fn default_prefs_for_splitter(
    id: SplitterId,
    mut current: PersistedLayoutPrefs,
) -> PersistedLayoutPrefs {
    let defaults = PersistedLayoutPrefs::default();
    match id {
        SplitterId::LeftDock => current.left_dock_width_px = defaults.left_dock_width_px,
        SplitterId::RightDock => current.right_dock_width_px = defaults.right_dock_width_px,
        SplitterId::BottomDrawer => {
            current.bottom_drawer_height_px = defaults.bottom_drawer_height_px;
        }
        SplitterId::GitRefs => current.git_refs_width_px = defaults.git_refs_width_px,
        SplitterId::GitDetails => current.git_details_width_px = defaults.git_details_width_px,
        SplitterId::EditorSplit(_) => {}
    }
    current.sanitized()
}

#[cfg(test)]
mod tests;
