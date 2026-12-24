// @author kongweiguang
#![deny(unsafe_code)]

//! Shared bounded viewport windowing, scrollbar geometry, and pointer-hover scroll routing.

use kpui::prelude::{Point, Px};

use super::drawer::{
    DIFF_TOOLBAR_HEIGHT_PX, DrawerMode, STATUSBAR_HEIGHT_PX, SideDockVisibility, TOPBAR_HEIGHT_PX,
    VERTICAL_CHROME_GAPS_PX, effective_side_docks, split_bottom_height,
};
use super::{DockArea, PanelId, ShellState};

const STRIPE_WIDTH_PX: f32 = 38.0;
const LEFT_DOCK_WIDTH_PX: f32 = 264.0;
const RIGHT_DOCK_WIDTH_PX: f32 = 280.0;
const GIT_LOG_RAIL_PX: f32 = 28.0;
const GIT_LOG_REFS_PX: f32 = 164.0;
const GIT_LOG_DETAILS_PX: f32 = 300.0;

/// Measured visible-row window shared by virtualized lists and scrollbar thumb indicators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListViewport {
    pub(crate) first_visible: usize,
    pub(crate) visible_count: usize,
    pub(crate) overscan: usize,
    pub(crate) total_count: usize,
}

impl ListViewport {
    /// Builds a clamped viewport window from `scroll_offset`, `visible_count`, and `total_count`.
    #[must_use]
    pub(crate) fn new(
        scroll_offset: usize,
        visible_count: usize,
        overscan: usize,
        total_count: usize,
    ) -> Self {
        let mut viewport = Self {
            first_visible: scroll_offset,
            visible_count: visible_count.max(1),
            overscan,
            total_count,
        };
        viewport.clamp_scroll();
        viewport
    }

    /// Maximum legal top-row offset so panes never scroll into mostly blank space.
    #[must_use]
    pub(crate) const fn max_offset(&self) -> usize {
        self.total_count.saturating_sub(self.visible_count)
    }

    /// Clamps `first_visible` into `0..=max_offset()`.
    pub(crate) fn clamp_scroll(&mut self) {
        self.first_visible = self.first_visible.min(self.max_offset());
    }

    /// Returns the bounded slice range `start..end` including optional overscan rows.
    #[must_use]
    pub(crate) fn visible_range(&self) -> std::ops::Range<usize> {
        let start = self.first_visible.min(self.total_count);
        let end = start
            .saturating_add(self.visible_count)
            .saturating_add(self.overscan)
            .min(self.total_count);
        start..end
    }

    /// Returns `(top_px, thumb_px)` for a slim vertical scrollbar, or `None` when no overflow exists.
    #[must_use]
    pub(crate) fn scrollbar_thumb(&self, track_px: f32) -> Option<(f32, f32)> {
        if self.total_count <= self.visible_count || !track_px.is_finite() || track_px <= 16.0 {
            return None;
        }
        let ratio = (self.visible_count as f32 / self.total_count as f32).clamp(0.0, 1.0);
        let thumb_px = (track_px * ratio).max(20.0).min(track_px);
        let max_scroll = self.max_offset().max(1) as f32;
        let progress = (self.first_visible as f32 / max_scroll).clamp(0.0, 1.0);
        let top_px = (track_px - thumb_px) * progress;
        Some((top_px, thumb_px))
    }
}

/// Logical scrollable region targeted by pointer-hover wheel routing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollRegion {
    Editor,
    Diff,
    LeftDock(PanelId),
    RightDock(PanelId),
    BottomTerminal,
    BottomGitRefs,
    BottomGitGraph,
    BottomGitDetails,
    BottomGitConsole,
    BottomOther(PanelId),
}

/// Independent scroll offsets persisted per virtualized workbench pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PaneScrollOffsets {
    pub(crate) explorer: usize,
    pub(crate) search: usize,
    pub(crate) commit: usize,
    pub(crate) outline: usize,
    pub(crate) problems: usize,
    pub(crate) terminal: usize,
    pub(crate) git_refs: usize,
    pub(crate) git_console: usize,
}

impl PaneScrollOffsets {
    /// Applies a signed row delta to `current`, clamping against `total.saturating_sub(visible)`.
    pub(crate) fn step(current: &mut usize, delta: i64, total: usize, visible: usize) -> bool {
        let max_offset = total.saturating_sub(visible.max(1));
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs() as usize)
        } else {
            current.saturating_add(delta as usize)
        }
        .min(max_offset);
        let changed = next != *current;
        *current = next;
        changed
    }
}

/// Resolves which pane sits beneath `pointer` so mouse-wheel scrolling only moves that pane.
pub(crate) fn hit_test_scroll_region(
    shell: &ShellState,
    pointer: Point<Px>,
    diff_active: bool,
) -> ScrollRegion {
    let x = pointer.x.0;
    let y = pointer.y.0;
    let vw = shell.viewport_width;
    let vh = shell.viewport_height;
    let drawer = shell.drawer_mode_with_diff(vh, diff_active);
    let bottom_height = match drawer {
        DrawerMode::Hidden => 0.0,
        DrawerMode::Split => split_bottom_height(vh, diff_active),
        DrawerMode::FullBody => (vh - TOPBAR_HEIGHT_PX - STATUSBAR_HEIGHT_PX).max(0.0),
    };
    let bottom_top = vh - STATUSBAR_HEIGHT_PX - bottom_height;
    if drawer != DrawerMode::Hidden
        && y >= bottom_top
        && y <= vh - STATUSBAR_HEIGHT_PX
        && x >= STRIPE_WIDTH_PX
        && x <= vw - STRIPE_WIDTH_PX
    {
        return hit_test_bottom_region(shell, x, vw);
    }
    if drawer == DrawerMode::FullBody || y < TOPBAR_HEIGHT_PX || y > bottom_top {
        return center_region(diff_active);
    }
    let docks = effective_side_docks(
        vw,
        SideDockVisibility {
            left: shell.left.open,
            right: shell.right.open,
        },
    );
    let left_edge = STRIPE_WIDTH_PX
        + if docks.left {
            LEFT_DOCK_WIDTH_PX + 6.0
        } else {
            0.0
        };
    let right_edge = vw
        - STRIPE_WIDTH_PX
        - if docks.right {
            RIGHT_DOCK_WIDTH_PX + 6.0
        } else {
            0.0
        };
    if docks.left && x >= STRIPE_WIDTH_PX && x < left_edge {
        return ScrollRegion::LeftDock(shell.left.active);
    }
    if docks.right && x > right_edge && x <= vw - STRIPE_WIDTH_PX {
        return ScrollRegion::RightDock(shell.right.active);
    }
    let _ = (
        VERTICAL_CHROME_GAPS_PX,
        DIFF_TOOLBAR_HEIGHT_PX,
        DockArea::Bottom,
    );
    center_region(diff_active)
}

fn hit_test_bottom_region(shell: &ShellState, x: f32, vw: f32) -> ScrollRegion {
    match shell.bottom.active {
        PanelId::Terminal => ScrollRegion::BottomTerminal,
        PanelId::Git if shell.git_console => ScrollRegion::BottomGitConsole,
        PanelId::Git => {
            let content_left = STRIPE_WIDTH_PX + GIT_LOG_RAIL_PX;
            let refs_right = content_left
                + if shell.git_tree_collapsed {
                    0.0
                } else {
                    GIT_LOG_REFS_PX
                };
            let details_left = (vw - STRIPE_WIDTH_PX - GIT_LOG_DETAILS_PX).max(refs_right);
            if !shell.git_tree_collapsed && x >= content_left && x < refs_right {
                ScrollRegion::BottomGitRefs
            } else if x >= details_left {
                ScrollRegion::BottomGitDetails
            } else {
                ScrollRegion::BottomGitGraph
            }
        }
        other => ScrollRegion::BottomOther(other),
    }
}

const fn center_region(diff_active: bool) -> ScrollRegion {
    if diff_active {
        ScrollRegion::Diff
    } else {
        ScrollRegion::Editor
    }
}

/// Estimates how many `row_height_px` rows fit inside one side dock panel body.
pub(crate) fn side_dock_visible_rows(
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
    header_overhead_px: f32,
    row_height_px: f32,
) -> usize {
    if drawer == DrawerMode::FullBody || !viewport_height.is_finite() || row_height_px <= 0.0 {
        return 0;
    }
    let bottom_h = if drawer == DrawerMode::Split {
        split_bottom_height(viewport_height, diff_toolbar)
    } else {
        0.0
    };
    let available = (viewport_height
        - TOPBAR_HEIGHT_PX
        - STATUSBAR_HEIGHT_PX
        - VERTICAL_CHROME_GAPS_PX
        - bottom_h
        - header_overhead_px)
        .max(row_height_px);
    (available / row_height_px).floor().max(1.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_viewport_clamps_offset_and_computes_scrollbar_thumb() {
        let vp = ListViewport::new(999, 10, 2, 25);
        assert_eq!(vp.first_visible, 15);
        assert_eq!(vp.visible_range(), 15..25);
        let (top, thumb) = vp
            .scrollbar_thumb(200.0)
            .unwrap_or_else(|| panic!("expected thumb"));
        assert!((thumb - 80.0).abs() < 0.01);
        assert!((top - 120.0).abs() < 0.01);
        assert!(
            ListViewport::new(0, 20, 2, 10)
                .scrollbar_thumb(200.0)
                .is_none()
        );
    }
}
