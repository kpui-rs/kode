// @author kongweiguang
#![deny(unsafe_code)]

//! Live workbench chrome geometry for splitter hit testing delegated to `LayoutGeometry`.

use kpui::prelude::{Px, Rect, Size};

use super::{SPLITTER_HIT_PX, SplitterId};
use crate::workbench_app::geometry::{GeometryInput, LayoutGeometry, PANEL_HEADER_H, STRIPE_W};
use crate::workbench_app::layout_prefs::{
    GIT_LOG_RAIL_PX, GitPaneVisibility, PersistedLayoutPrefs,
};
use crate::workbench_app::shell_state::DrawerMode;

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
    /// Computes the single-source `LayoutGeometry` matching this metrics snapshot.
    #[must_use]
    pub(crate) fn geometry(&self) -> LayoutGeometry {
        LayoutGeometry::compute(
            Size::new(Px(self.viewport_width), Px(self.viewport_height)),
            &self.prefs,
            GeometryInput {
                maximized: false,
                left_open: self.left_open,
                right_open: self.right_open,
                bottom_open: self.drawer_mode != DrawerMode::Hidden,
                bottom_is_git_log: self.git_panel_active,
                collapse_progress: 1.0,
            },
        )
    }

    /// Returns the logical 4px hit seam of `id` directly from `LayoutGeometry`.
    #[must_use]
    pub(crate) fn splitter_rect(&self, id: SplitterId) -> Option<Rect<Px>> {
        let geom = self.geometry();
        match id {
            SplitterId::LeftDock | SplitterId::RightDock | SplitterId::BottomDrawer => {
                geom.splitter_rect(id)
            }
            SplitterId::GitRefs => {
                let bottom = geom.bottom_dock?;
                self.git_refs_rect(bottom.origin.y.0, bottom.size.height.0)
            }
            SplitterId::GitDetails => {
                let bottom = geom.bottom_dock?;
                self.git_details_rect(bottom.origin.y.0, bottom.size.height.0)
            }
        }
    }

    fn git_refs_rect(&self, bottom_top: f32, bottom_h: f32) -> Option<Rect<Px>> {
        let git_h = (bottom_h - PANEL_HEADER_H).max(0.0);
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
                STRIPE_W + GIT_LOG_RAIL_PX + RAIL_DIVIDER_PX + eff_refs,
                bottom_top + PANEL_HEADER_H,
                SPLITTER_HIT_PX,
                git_h,
            )
        })
    }

    fn git_details_rect(&self, bottom_top: f32, bottom_h: f32) -> Option<Rect<Px>> {
        let git_h = (bottom_h - PANEL_HEADER_H).max(0.0);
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
                self.viewport_width - STRIPE_W - eff_details - SPLITTER_HIT_PX,
                bottom_top + PANEL_HEADER_H,
                SPLITTER_HIT_PX,
                git_h,
            )
        })
    }
}

pub(super) fn rect_px(x: f32, y: f32, w: f32, h: f32) -> Rect<Px> {
    Rect::from_xywh(x, y, w.max(0.0), h.max(0.0))
}
