// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive splitter handles, cursor resolution, drag state machine, and layout overrides.

mod metrics;
mod styles;

pub(crate) use self::metrics::SplitterLayoutMetrics;
pub(crate) use self::styles::SplitterStyles;

#[cfg(test)]
use kpui::prelude::CursorIcon;
#[cfg(test)]
use kpui::prelude::Size;
use kpui::prelude::{
    CaptureRequest, LayoutOverride, LayoutOverrideFlags, NodeKey, Point, Px, Rect,
};

use crate::theme::metrics::{STRIPE_W, TOP_BAR};
use crate::workbench_app::layout_prefs::{
    DOCK_SPLITTER_GAP_PX, GIT_LOG_RAIL_PX, MAX_BOTTOM_DRAWER_HEIGHT_PX, MAX_GIT_DETAILS_WIDTH_PX,
    MAX_GIT_REFS_WIDTH_PX, MAX_LEFT_DOCK_WIDTH_PX, MAX_RIGHT_DOCK_WIDTH_PX,
    MIN_BOTTOM_DRAWER_HEIGHT_PX, MIN_CENTER_EDITOR_WIDTH_PX, MIN_GIT_DETAILS_WIDTH_PX,
    MIN_GIT_GRAPH_WIDTH_PX, MIN_GIT_REFS_WIDTH_PX, MIN_LEFT_DOCK_WIDTH_PX, MIN_RIGHT_DOCK_WIDTH_PX,
    PersistedLayoutPrefs,
};
#[cfg(test)]
use crate::workbench_app::shell_state::DrawerMode;
use crate::workbench_app::shell_state::{
    EDITOR_LINE_HEIGHT_PX, EDITOR_SURFACE_PAD_BOTTOM_PX, EDITOR_SURFACE_PAD_TOP_PX,
    STATUSBAR_HEIGHT_PX, SideDockVisibility, TABBAR_HEIGHT_PX, VERTICAL_CHROME_GAPS_PX,
};

/// Mirrors `shell_state::drawer::MIN_EDITOR_LINES` (kept local to avoid editing `shell_state.rs`).
const MIN_EDITOR_LINES: f32 = 12.0;

/// Total hit-target thickness in logical pixels for every splitter handle.
pub(crate) const SPLITTER_HIT_PX: f32 = 4.0;
/// Extra perpendicular grab slop added on each side of a splitter during pointer hit testing.
///
/// Covers both the 4px seam itself and minor layout padding shifts (e.g. dock gap vs seam).
pub(crate) const SPLITTER_GRAB_SLOP_PX: f32 = 8.0;
/// Crisp visible center divider thickness drawn inside the 4px hit handle.
pub(crate) const SPLITTER_LINE_PX: f32 = 1.0;

/// Resizable pane boundary owned by the workbench splitter controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SplitterId {
    LeftDock,
    RightDock,
    BottomDrawer,
    GitRefs,
    GitDetails,
}

impl SplitterId {
    /// All splitter boundaries in deterministic hit-testing order.
    pub(crate) const ALL: [Self; 5] = [
        Self::LeftDock,
        Self::RightDock,
        Self::BottomDrawer,
        Self::GitRefs,
        Self::GitDetails,
    ];

    /// Returns the OS resize cursor matching this boundary's drag axis.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn cursor(self) -> CursorIcon {
        match self {
            Self::BottomDrawer => CursorIcon::NsResize,
            Self::LeftDock | Self::RightDock | Self::GitRefs | Self::GitDetails => {
                CursorIcon::EwResize
            }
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
        }
    }
}

/// Active splitter drag anchor stored relative to the initial pointer-down position.
#[derive(Clone, Copy, Debug)]
struct ActiveSplitterDrag {
    id: SplitterId,
    start_point: Point<Px>,
    start_prefs: PersistedLayoutPrefs,
    latest_prefs: PersistedLayoutPrefs,
    dirty: bool,
}

/// Pure drag state machine managing hit testing, pointer capture, clamping, and commit.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SplitterDragState {
    active: Option<ActiveSplitterDrag>,
}

impl SplitterDragState {
    /// Creates an idle splitter drag state.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self { active: None }
    }

    /// Returns the currently dragged splitter boundary, if any.
    #[must_use]
    pub(crate) fn active_drag(&self) -> Option<SplitterId> {
        self.active.map(|drag| drag.id)
    }

    /// Returns which visible splitter handle sits beneath `point`, if any.
    #[must_use]
    pub(crate) fn hit_test(
        point: Point<Px>,
        layout_metrics: &SplitterLayoutMetrics,
    ) -> Option<SplitterId> {
        if !point.x.0.is_finite() || !point.y.0.is_finite() {
            return None;
        }
        SplitterId::ALL.into_iter().find(|id| {
            layout_metrics
                .splitter_rect(*id)
                .is_some_and(|rect| rect_contains_with_slop(rect, *id, point))
        })
    }

    /// Captures the pointer and records the anchor prefs when starting a splitter drag.
    pub(crate) fn begin_drag(
        &mut self,
        id: SplitterId,
        point: Point<Px>,
        prefs: PersistedLayoutPrefs,
    ) -> CaptureRequest {
        let sanitized = prefs.sanitized();
        self.active = Some(ActiveSplitterDrag {
            id,
            start_point: point,
            start_prefs: sanitized,
            latest_prefs: sanitized,
            dirty: false,
        });
        CaptureRequest::Start
    }

    /// Recomputes clamped layout preferences from the pointer-down anchor without drift.
    ///
    /// Keeps the center editor at least `MIN_CENTER_EDITOR_WIDTH_PX` (240px) wide and the
    /// bottom drawer at least `MIN_BOTTOM_DRAWER_HEIGHT_PX` (120px) tall. Returns `Some`
    /// only when the resulting preference changed, without persisting to JSONC.
    pub(crate) fn update_drag_with_metrics(
        &mut self,
        point: Point<Px>,
        metrics: &SplitterLayoutMetrics,
        prefs: &PersistedLayoutPrefs,
    ) -> Option<PersistedLayoutPrefs> {
        let drag = self.active.as_mut()?;
        if !point.x.0.is_finite()
            || !point.y.0.is_finite()
            || !metrics.viewport_width.is_finite()
            || !metrics.viewport_height.is_finite()
        {
            return None;
        }
        let dx = point.x.0 - drag.start_point.x.0;
        let dy = point.y.0 - drag.start_point.y.0;
        let next = apply_drag_delta(drag.id, drag.start_prefs, dx, dy, metrics);
        if prefs_nearly_equal(next, *prefs) {
            return None;
        }
        drag.latest_prefs = next;
        drag.dirty = !prefs_nearly_equal(next, drag.start_prefs);
        Some(next)
    }

    #[cfg(test)]
    pub(crate) fn update_drag(
        &mut self,
        point: Point<Px>,
        viewport: Size<Px>,
        prefs: &PersistedLayoutPrefs,
    ) -> Option<PersistedLayoutPrefs> {
        let metrics = SplitterLayoutMetrics {
            viewport_width: viewport.width.0,
            viewport_height: viewport.height.0,
            drawer_mode: DrawerMode::Split,
            diff_toolbar_active: false,
            left_open: true,
            right_open: false,
            git_panel_active: true,
            git_refs_visible: true,
            git_details_visible: false,
            prefs: *prefs,
        };
        self.update_drag_with_metrics(point, &metrics, prefs)
    }

    /// Ends the active drag, releasing pointer capture and returning prefs only if changed.
    pub(crate) fn end_drag(&mut self) -> (CaptureRequest, Option<PersistedLayoutPrefs>) {
        let Some(drag) = self.active.take() else {
            return (CaptureRequest::Keep, None);
        };
        let to_persist = drag.dirty.then_some(drag.latest_prefs);
        (CaptureRequest::Release, to_persist)
    }

    /// Cancels an active drag without requesting JSONC persistence.
    pub(crate) fn cancel_drag(&mut self) -> CaptureRequest {
        if self.active.take().is_some() {
            CaptureRequest::Release
        } else {
            CaptureRequest::Keep
        }
    }

    /// Resolves the resize cursor for the active drag or hovered splitter handle.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn active_cursor(
        &self,
        hover_point: Point<Px>,
        metrics: &SplitterLayoutMetrics,
    ) -> Option<CursorIcon> {
        if let Some(drag) = self.active {
            return Some(drag.id.cursor());
        }
        Self::hit_test(hover_point, metrics).map(SplitterId::cursor)
    }
}

/// Applies pointer delta from the initial anchor while protecting opposite open panes.
fn apply_drag_delta(
    id: SplitterId,
    start: PersistedLayoutPrefs,
    dx: f32,
    dy: f32,
    metrics: &SplitterLayoutMetrics,
) -> PersistedLayoutPrefs {
    let mut next = start;
    let body = (metrics.viewport_width - 2.0 * STRIPE_W).max(0.0);
    let git_body = (body - GIT_LOG_RAIL_PX).max(0.0);
    let docks = crate::workbench_app::shell_state::effective_side_docks(
        metrics.viewport_width,
        SideDockVisibility {
            left: metrics.left_open,
            right: metrics.right_open,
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
            let diff_h = if metrics.diff_toolbar_active {
                34.0
            } else {
                0.0
            };
            let fixed_chrome =
                TOP_BAR + STATUSBAR_HEIGHT_PX + VERTICAL_CHROME_GAPS_PX + diff_h;
            let upper_reserve = TABBAR_HEIGHT_PX
                + EDITOR_SURFACE_PAD_TOP_PX
                + EDITOR_SURFACE_PAD_BOTTOM_PX
                + MIN_EDITOR_LINES * EDITOR_LINE_HEIGHT_PX;
            let max_h = (metrics.viewport_height - fixed_chrome - upper_reserve)
                .clamp(MIN_BOTTOM_DRAWER_HEIGHT_PX, MAX_BOTTOM_DRAWER_HEIGHT_PX);
            next.bottom_drawer_height_px = (start.bottom_drawer_height_px - dy)
                .clamp(MIN_BOTTOM_DRAWER_HEIGHT_PX, max_h)
                .round();
        }
        SplitterId::GitRefs => {
            let details_reserve = if metrics.git_details_visible {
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
            let refs_reserve = if metrics.git_refs_visible {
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
        SplitterId::BottomDrawer => (0.0, SPLITTER_GRAB_SLOP_PX),
        SplitterId::LeftDock
        | SplitterId::RightDock
        | SplitterId::GitRefs
        | SplitterId::GitDetails => (SPLITTER_GRAB_SLOP_PX, 0.0),
    };
    point.x.0 >= rect.origin.x.0 - slop_x
        && point.x.0 < rect.origin.x.0 + rect.size.width.0 + slop_x
        && point.y.0 >= rect.origin.y.0 - slop_y
        && point.y.0 < rect.origin.y.0 + rect.size.height.0 + slop_y
}

#[cfg(test)]
mod tests;
