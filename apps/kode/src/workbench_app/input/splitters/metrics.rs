// @author kongweiguang
#![deny(unsafe_code)]

//! Live workbench chrome geometry for splitter hit testing and responsive drag clamping.

use kpui::prelude::{Px, Rect};

use super::{SPLITTER_HIT_PX, SplitterId};
use crate::workbench_app::layout_prefs::{
    GIT_LOG_RAIL_PX, GitPaneVisibility, PersistedLayoutPrefs, STRIPE_WIDTH_PX,
};
use crate::workbench_app::shell_state::{
    DrawerMode, STATUSBAR_HEIGHT_PX, SideDockVisibility, TOPBAR_HEIGHT_PX, effective_side_docks,
};

const BOTTOM_HEADER_PX: f32 = 32.0;
const RAIL_DIVIDER_PX: f32 = 1.0;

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
            SPLITTER_HIT_PX
        } else {
            0.0
        };
        let upper_h = (bottom_top - upper_gap - TOPBAR_HEIGHT_PX).max(0.0);

        match id {
            SplitterId::LeftDock => self.left_dock_rect(upper_h),
            SplitterId::RightDock => self.right_dock_rect(upper_h),
            SplitterId::BottomDrawer => self.bottom_drawer_rect(bottom_top),
            SplitterId::GitRefs => self.git_refs_rect(bottom_top, bottom_h),
            SplitterId::GitDetails => self.git_details_rect(bottom_top, bottom_h),
        }
    }

    fn left_dock_rect(&self, upper_h: f32) -> Option<Rect<Px>> {
        let inner_h = (upper_h - 12.0).max(0.0);
        if self.drawer_mode == DrawerMode::FullBody || inner_h <= 0.0 {
            return None;
        }
        let docks = effective_side_docks(
            self.viewport_width,
            SideDockVisibility {
                left: self.left_open,
                right: self.right_open,
            },
        );
        if !docks.left {
            return None;
        }
        let eff_left = self.prefs.effective_left_width(self.viewport_width, docks);
        (eff_left > 0.0).then(|| {
            // `kode/upper-row` has 6px outer padding and 6px gaps around the 4px splitter handle.
            rect_px(
                STRIPE_WIDTH_PX + 6.0 + eff_left + 6.0,
                TOPBAR_HEIGHT_PX + 6.0,
                SPLITTER_HIT_PX,
                inner_h,
            )
        })
    }

    fn right_dock_rect(&self, upper_h: f32) -> Option<Rect<Px>> {
        let inner_h = (upper_h - 12.0).max(0.0);
        if self.drawer_mode == DrawerMode::FullBody || inner_h <= 0.0 {
            return None;
        }
        let docks = effective_side_docks(
            self.viewport_width,
            SideDockVisibility {
                left: self.left_open,
                right: self.right_open,
            },
        );
        if !docks.right {
            return None;
        }
        let eff_right = self.prefs.effective_right_width(self.viewport_width, docks);
        (eff_right > 0.0).then(|| {
            // Mirror left dock: 6px outer padding + eff_right + 6px gap + 4px handle width.
            rect_px(
                self.viewport_width - STRIPE_WIDTH_PX - 6.0 - eff_right - 6.0 - SPLITTER_HIT_PX,
                TOPBAR_HEIGHT_PX + 6.0,
                SPLITTER_HIT_PX,
                inner_h,
            )
        })
    }

    fn bottom_drawer_rect(&self, bottom_top: f32) -> Option<Rect<Px>> {
        if self.drawer_mode != DrawerMode::Split {
            return None;
        }
        let w = (self.viewport_width - 2.0 * STRIPE_WIDTH_PX).max(0.0);
        (w > 0.0).then(|| {
            rect_px(
                STRIPE_WIDTH_PX,
                bottom_top - SPLITTER_HIT_PX,
                w,
                SPLITTER_HIT_PX,
            )
        })
    }

    fn git_refs_rect(&self, bottom_top: f32, bottom_h: f32) -> Option<Rect<Px>> {
        let git_h = (bottom_h - BOTTOM_HEADER_PX).max(0.0);
        if self.drawer_mode == DrawerMode::Hidden
            || !self.git_panel_active
            || !self.git_refs_visible
            || git_h <= 0.0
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
                STRIPE_WIDTH_PX + GIT_LOG_RAIL_PX + RAIL_DIVIDER_PX + eff_refs,
                bottom_top + BOTTOM_HEADER_PX,
                SPLITTER_HIT_PX,
                git_h,
            )
        })
    }

    fn git_details_rect(&self, bottom_top: f32, bottom_h: f32) -> Option<Rect<Px>> {
        let git_h = (bottom_h - BOTTOM_HEADER_PX).max(0.0);
        if self.drawer_mode == DrawerMode::Hidden
            || !self.git_panel_active
            || !self.git_details_visible
            || git_h <= 0.0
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
                self.viewport_width - STRIPE_WIDTH_PX - eff_details - SPLITTER_HIT_PX,
                bottom_top + BOTTOM_HEADER_PX,
                SPLITTER_HIT_PX,
                git_h,
            )
        })
    }
}

pub(super) fn rect_px(x: f32, y: f32, w: f32, h: f32) -> Rect<Px> {
    Rect::from_xywh(x, y, w.max(0.0), h.max(0.0))
}
