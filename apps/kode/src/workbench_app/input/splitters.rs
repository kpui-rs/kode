// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive splitter handles, cursor resolution, drag state machine, and layout overrides.

mod styles;

pub(crate) use self::styles::SplitterStyles;

use kpui::prelude::{
    CaptureRequest, CursorIcon, LayoutOverride, LayoutOverrideFlags, NodeKey, Point, Px, Rect, Size,
};

use crate::workbench_app::layout_prefs::{
    DOCK_SPLITTER_GAP_PX, GIT_LOG_RAIL_PX, GitPaneVisibility, MAX_BOTTOM_DRAWER_HEIGHT_PX,
    MAX_GIT_DETAILS_WIDTH_PX, MAX_GIT_REFS_WIDTH_PX, MAX_LEFT_DOCK_WIDTH_PX,
    MAX_RIGHT_DOCK_WIDTH_PX, MIN_BOTTOM_DRAWER_HEIGHT_PX, MIN_CENTER_EDITOR_WIDTH_PX,
    MIN_GIT_DETAILS_WIDTH_PX, MIN_GIT_GRAPH_WIDTH_PX, MIN_GIT_REFS_WIDTH_PX,
    MIN_LEFT_DOCK_WIDTH_PX, MIN_RIGHT_DOCK_WIDTH_PX, PersistedLayoutPrefs, STRIPE_WIDTH_PX,
};
use crate::workbench_app::shell_state::{
    DrawerMode, EDITOR_LINE_HEIGHT_PX, EDITOR_SURFACE_PAD_BOTTOM_PX, EDITOR_SURFACE_PAD_TOP_PX,
    STATUSBAR_HEIGHT_PX, SideDockVisibility, TABBAR_HEIGHT_PX, TOPBAR_HEIGHT_PX,
    VERTICAL_CHROME_GAPS_PX,
};

/// Mirrors `shell_state::drawer::MIN_EDITOR_LINES` (kept local to avoid editing `shell_state.rs`).
const MIN_EDITOR_LINES: f32 = 12.0;

/// Total hit-target thickness in logical pixels for every splitter handle.
pub(crate) const SPLITTER_HIT_PX: f32 = 4.0;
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

    /// Reports whether this handle renders as a vertical bar (horizontal resize drag).
    #[must_use]
    pub(crate) const fn is_vertical_bar(self) -> bool {
        !matches!(self, Self::BottomDrawer)
    }
}

/// Snapshot of live workbench chrome geometry consumed by splitter hit testing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SplitterLayoutMetrics {
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    pub(crate) drawer_mode: DrawerMode,
    pub(crate) diff_toolbar_active: bool,
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    pub(crate) git_panel_active: bool,
    pub(crate) git_refs_visible: bool,
    pub(crate) git_details_visible: bool,
    pub(crate) prefs: PersistedLayoutPrefs,
}

impl SplitterLayoutMetrics {
    /// Computes the logical 4px hit rectangle of `id` when that boundary is currently visible.
    #[must_use]
    pub(crate) fn splitter_rect(&self, id: SplitterId) -> Option<Rect<Px>> {
        let vw = self.viewport_width;
        let vh = self.viewport_height;
        if !vw.is_finite() || !vh.is_finite() || vw <= 0.0 || vh <= 0.0 {
            return None;
        }
        let bottom_h = match self.drawer_mode {
            DrawerMode::Hidden => 0.0,
            DrawerMode::Split => self
                .prefs
                .effective_bottom_height(vh, self.diff_toolbar_active),
            DrawerMode::FullBody => (vh - TOPBAR_HEIGHT_PX - STATUSBAR_HEIGHT_PX).max(0.0),
        };
        let bottom_top = vh - STATUSBAR_HEIGHT_PX - bottom_h;
        let upper_gap = if self.drawer_mode == DrawerMode::Split {
            DOCK_SPLITTER_GAP_PX
        } else {
            0.0
        };
        let upper_h = (bottom_top - upper_gap - TOPBAR_HEIGHT_PX).max(0.0);
        let center_offset = (DOCK_SPLITTER_GAP_PX - SPLITTER_HIT_PX) * 0.5;
        let outer_offset = (DOCK_SPLITTER_GAP_PX + SPLITTER_HIT_PX) * 0.5;

        match id {
            SplitterId::LeftDock => self.left_dock_rect(upper_h, center_offset),
            SplitterId::RightDock => self.right_dock_rect(upper_h, outer_offset),
            SplitterId::BottomDrawer => self.bottom_drawer_rect(bottom_top, outer_offset),
            SplitterId::GitRefs => self.git_refs_rect(bottom_top, bottom_h, center_offset),
            SplitterId::GitDetails => self.git_details_rect(bottom_top, bottom_h, outer_offset),
        }
    }

    fn left_dock_rect(&self, upper_h: f32, center_offset: f32) -> Option<Rect<Px>> {
        if self.drawer_mode == DrawerMode::FullBody || upper_h <= 0.0 {
            return None;
        }
        let docks = SideDockVisibility {
            left: self.left_open,
            right: self.right_open,
        };
        let eff_left = self.prefs.effective_left_width(self.viewport_width, docks);
        (eff_left > 0.0).then(|| {
            rect_px(
                STRIPE_WIDTH_PX + eff_left + center_offset,
                TOPBAR_HEIGHT_PX,
                SPLITTER_HIT_PX,
                upper_h,
            )
        })
    }

    fn right_dock_rect(&self, upper_h: f32, outer_offset: f32) -> Option<Rect<Px>> {
        if self.drawer_mode == DrawerMode::FullBody || upper_h <= 0.0 {
            return None;
        }
        let docks = SideDockVisibility {
            left: self.left_open,
            right: self.right_open,
        };
        let eff_right = self.prefs.effective_right_width(self.viewport_width, docks);
        (eff_right > 0.0).then(|| {
            rect_px(
                self.viewport_width - STRIPE_WIDTH_PX - eff_right - outer_offset,
                TOPBAR_HEIGHT_PX,
                SPLITTER_HIT_PX,
                upper_h,
            )
        })
    }

    fn bottom_drawer_rect(&self, bottom_top: f32, outer_offset: f32) -> Option<Rect<Px>> {
        if self.drawer_mode != DrawerMode::Split {
            return None;
        }
        let w = (self.viewport_width - 2.0 * STRIPE_WIDTH_PX).max(0.0);
        (w > 0.0).then(|| {
            rect_px(
                STRIPE_WIDTH_PX,
                bottom_top - outer_offset,
                w,
                SPLITTER_HIT_PX,
            )
        })
    }

    fn git_refs_rect(
        &self,
        bottom_top: f32,
        bottom_h: f32,
        center_offset: f32,
    ) -> Option<Rect<Px>> {
        if self.drawer_mode == DrawerMode::Hidden
            || !self.git_panel_active
            || !self.git_refs_visible
            || bottom_h <= 0.0
        {
            return None;
        }
        let panes = GitPaneVisibility {
            refs_visible: self.git_refs_visible,
            details_visible: self.git_details_visible,
        };
        let eff_refs = self
            .prefs
            .effective_git_refs_width(self.viewport_width, panes);
        (eff_refs > 0.0).then(|| {
            rect_px(
                STRIPE_WIDTH_PX + GIT_LOG_RAIL_PX + eff_refs + center_offset,
                bottom_top,
                SPLITTER_HIT_PX,
                bottom_h,
            )
        })
    }

    fn git_details_rect(
        &self,
        bottom_top: f32,
        bottom_h: f32,
        outer_offset: f32,
    ) -> Option<Rect<Px>> {
        if self.drawer_mode == DrawerMode::Hidden
            || !self.git_panel_active
            || !self.git_details_visible
            || bottom_h <= 0.0
        {
            return None;
        }
        let panes = GitPaneVisibility {
            refs_visible: self.git_refs_visible,
            details_visible: self.git_details_visible,
        };
        let eff_details = self
            .prefs
            .effective_git_details_width(self.viewport_width, panes);
        (eff_details > 0.0).then(|| {
            rect_px(
                self.viewport_width - STRIPE_WIDTH_PX - eff_details - outer_offset,
                bottom_top,
                SPLITTER_HIT_PX,
                bottom_h,
            )
        })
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

    /// Returns the layout preferences captured at pointer-down for cancel rollback.
    #[must_use]
    pub(crate) fn start_prefs(&self) -> Option<PersistedLayoutPrefs> {
        self.active.map(|drag| drag.start_prefs)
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
                .is_some_and(|rect| rect_contains(rect, point))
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
    pub(crate) fn update_drag(
        &mut self,
        point: Point<Px>,
        viewport: Size<Px>,
        prefs: &PersistedLayoutPrefs,
    ) -> Option<PersistedLayoutPrefs> {
        let drag = self.active.as_mut()?;
        if !point.x.0.is_finite()
            || !point.y.0.is_finite()
            || !viewport.width.0.is_finite()
            || !viewport.height.0.is_finite()
        {
            return None;
        }
        let dx = point.x.0 - drag.start_point.x.0;
        let dy = point.y.0 - drag.start_point.y.0;
        let next = apply_drag_delta(drag.id, drag.start_prefs, dx, dy, viewport);
        if prefs_nearly_equal(next, *prefs) {
            return None;
        }
        drag.latest_prefs = next;
        drag.dirty = true;
        Some(next)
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

/// Applies pointer delta from the initial anchor while protecting minimum pane extents.
fn apply_drag_delta(
    id: SplitterId,
    start: PersistedLayoutPrefs,
    dx: f32,
    dy: f32,
    viewport: Size<Px>,
) -> PersistedLayoutPrefs {
    let mut next = start;
    let body = (viewport.width.0 - 2.0 * STRIPE_WIDTH_PX).max(0.0);
    let git_body = (body - GIT_LOG_RAIL_PX).max(0.0);
    match id {
        SplitterId::LeftDock => {
            let max_w = (body - MIN_CENTER_EDITOR_WIDTH_PX - DOCK_SPLITTER_GAP_PX)
                .clamp(0.0, MAX_LEFT_DOCK_WIDTH_PX);
            let min_w = MIN_LEFT_DOCK_WIDTH_PX.min(max_w);
            next.left_dock_width_px = (start.left_dock_width_px + dx).clamp(min_w, max_w).round();
        }
        SplitterId::RightDock => {
            let max_w = (body - MIN_CENTER_EDITOR_WIDTH_PX - DOCK_SPLITTER_GAP_PX)
                .clamp(0.0, MAX_RIGHT_DOCK_WIDTH_PX);
            let min_w = MIN_RIGHT_DOCK_WIDTH_PX.min(max_w);
            next.right_dock_width_px = (start.right_dock_width_px - dx).clamp(min_w, max_w).round();
        }
        SplitterId::BottomDrawer => {
            let fixed_chrome = TOPBAR_HEIGHT_PX + STATUSBAR_HEIGHT_PX + VERTICAL_CHROME_GAPS_PX;
            let upper_reserve = TABBAR_HEIGHT_PX
                + EDITOR_SURFACE_PAD_TOP_PX
                + EDITOR_SURFACE_PAD_BOTTOM_PX
                + MIN_EDITOR_LINES * EDITOR_LINE_HEIGHT_PX;
            let max_h = (viewport.height.0 - fixed_chrome - upper_reserve)
                .clamp(MIN_BOTTOM_DRAWER_HEIGHT_PX, MAX_BOTTOM_DRAWER_HEIGHT_PX);
            next.bottom_drawer_height_px = (start.bottom_drawer_height_px - dy)
                .clamp(MIN_BOTTOM_DRAWER_HEIGHT_PX, max_h)
                .round();
        }
        SplitterId::GitRefs => {
            let max_w = (git_body - MIN_GIT_GRAPH_WIDTH_PX - DOCK_SPLITTER_GAP_PX)
                .clamp(0.0, MAX_GIT_REFS_WIDTH_PX);
            let min_w = MIN_GIT_REFS_WIDTH_PX.min(max_w);
            next.git_refs_width_px = (start.git_refs_width_px + dx).clamp(min_w, max_w).round();
        }
        SplitterId::GitDetails => {
            let max_w = (git_body - MIN_GIT_GRAPH_WIDTH_PX - DOCK_SPLITTER_GAP_PX)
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

const fn rect_px(x: f32, y: f32, w: f32, h: f32) -> Rect<Px> {
    Rect::from_xywh(x, y, w, h)
}

fn rect_contains(rect: Rect<Px>, point: Point<Px>) -> bool {
    point.x.0 >= rect.origin.x.0
        && point.x.0 < rect.origin.x.0 + rect.size.width.0
        && point.y.0 >= rect.origin.y.0
        && point.y.0 < rect.origin.y.0 + rect.size.height.0
}

#[cfg(test)]
mod tests;
