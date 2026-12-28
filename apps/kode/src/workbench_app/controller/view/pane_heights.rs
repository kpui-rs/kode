// @author kongweiguang
#![deny(unsafe_code)]

//! Real laid-out pane heights captured from `EventCtx::committed_viewport_height`.
//!
//! Eliminates `window_height - constants` row-budget truncation by driving Editor, Explorer,
//! Outline, Commit, Search, Git Log, and Terminal row windows from committed container bounds
//! through `kpui::kit::UniformList`.

use kpui::kit::UniformList;
use kpui::prelude::{EventCtx, NodeKey, Px};
use kpui::types::LocalNodeKey;

use crate::theme::metrics::TOP_BAR;
use crate::workbench_app::chrome::tokens::SPLITTER_HIT_PX;
use crate::workbench_app::shell_state::{
    DIFF_TOOLBAR_HEIGHT_PX, DockArea, DrawerMode, STATUSBAR_HEIGHT_PX, TABBAR_HEIGHT_PX,
    VERTICAL_CHROME_GAPS_PX, split_bottom_height,
};

/// Actual rendered height of one editor line row (`chrome/layout/editor.rs` uses `fixed(22.0)`).
pub(crate) use crate::workbench_app::chrome::tokens::{
    EDITOR_ACTUAL_ROW_HEIGHT_PX, EDITOR_SURFACE_PADDING_PX, HEIGHT_CHANGE_EPS_PX,
    TERMINAL_CHROME_OVERHEAD_PX, TERMINAL_ROW_HEIGHT_PX,
};

/// Snapshot of real committed container heights synced from KPUI's last layout pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CommittedPaneHeights {
    pub(crate) editor_surface_px: Option<f32>,
    pub(crate) explorer_tree_px: Option<f32>,
    pub(crate) outline_px: Option<f32>,
    pub(crate) commit_px: Option<f32>,
    pub(crate) search_px: Option<f32>,
    pub(crate) git_log_px: Option<f32>,
    pub(crate) terminal_px: Option<f32>,
    /// Committed terminal content width in logical pixels (grid body), used for exact column math.
    pub(crate) terminal_content_w_px: Option<f32>,
}

impl CommittedPaneHeights {
    /// Reads real laid-out heights from `EventCtx`, returning `true` when any pane changed.
    pub(crate) fn sync_from_ctx(&mut self, ctx: &EventCtx<'_>) -> bool {
        let mut changed = false;
        changed |= update_height(
            &mut self.editor_surface_px,
            query_h(ctx, "kode/editor/surface"),
        );
        changed |= update_height(
            &mut self.explorer_tree_px,
            query_h(ctx, "kode/project/tree"),
        );
        changed |= update_height(&mut self.outline_px, query_h(ctx, "kode/outline"));
        changed |= update_height(&mut self.commit_px, query_h(ctx, "kode/commit"));
        changed |= update_height(&mut self.search_px, query_h(ctx, "kode/search"));
        changed |= update_height(&mut self.git_log_px, query_h(ctx, "kode/git_log/root"));
        changed |= update_height(&mut self.terminal_px, query_h(ctx, "kode/terminal/root"));
        changed |= update_width(
            &mut self.terminal_content_w_px,
            query_w(ctx, "kode/terminal/root"),
        );
        changed
    }

    /// Computes full visible editor line count from committed `kode/editor/surface` height
    /// using the default compact `16.0px` row height.
    #[must_use]
    pub(crate) fn editor_visible_lines(
        self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
    ) -> u64 {
        self.editor_visible_lines_with_row_height(
            viewport_height,
            drawer,
            diff_toolbar,
            EDITOR_ACTUAL_ROW_HEIGHT_PX,
        )
    }

    /// Computes full visible editor line count for a live font-tier row height in logical pixels.
    #[must_use]
    pub(crate) fn editor_visible_lines_with_row_height(
        self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        row_height_px: f32,
    ) -> u64 {
        if drawer == DrawerMode::FullBody || !viewport_height.is_finite() {
            return 0;
        }
        let row_h = if row_height_px.is_finite() && row_height_px > 0.0 {
            row_height_px
        } else {
            EDITOR_ACTUAL_ROW_HEIGHT_PX
        };
        let inner_px = self
            .editor_surface_px
            .filter(|h| h.is_finite() && *h > EDITOR_SURFACE_PADDING_PX)
            .map(|h| (h - EDITOR_SURFACE_PADDING_PX).max(0.0))
            .unwrap_or_else(|| {
                let bottom_h = if drawer == DrawerMode::Split {
                    split_bottom_height(viewport_height, diff_toolbar)
                } else {
                    0.0
                };
                let splitter_h = if drawer == DrawerMode::Split {
                    SPLITTER_HIT_PX
                } else {
                    0.0
                };
                let diff_extra = if diff_toolbar && drawer == DrawerMode::Split {
                    DIFF_TOOLBAR_HEIGHT_PX
                } else {
                    0.0
                };
                let reserved = TOP_BAR
                    + STATUSBAR_HEIGHT_PX
                    + TABBAR_HEIGHT_PX
                    + EDITOR_SURFACE_PADDING_PX
                    + VERTICAL_CHROME_GAPS_PX
                    + bottom_h
                    + splitter_h
                    + diff_extra;
                (viewport_height - reserved).max(0.0)
            });
        // Only whole rows may be emitted so the clipped viewport never shows a partial bottom line.
        (inner_px / row_h).floor().max(0.0) as u64
    }

    /// Computes visible rows for Explorer, Outline, Commit, or Search using committed container height.
    #[must_use]
    pub(crate) fn side_panel_visible_rows(
        self,
        committed_px: Option<f32>,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        header_overhead_px: f32,
        row_height_px: f32,
    ) -> usize {
        if drawer == DrawerMode::FullBody || !viewport_height.is_finite() || row_height_px <= 0.0 {
            return 0;
        }
        let inner_px = committed_px
            .filter(|h| h.is_finite() && *h > 0.0)
            .map(|h| (h - header_overhead_px).max(row_height_px))
            .unwrap_or_else(|| {
                let fallback_overhead = header_overhead_px.max(40.0);
                fallback_side_body_px(viewport_height, drawer, diff_toolbar, fallback_overhead)
            });
        uniform_visible_count(inner_px, row_height_px)
    }

    /// Computes visible Git Log commit rows from real committed `kode/git_log/root` height.
    #[must_use]
    pub(crate) fn git_log_visible_rows(
        self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
    ) -> usize {
        if let Some(h) = self.git_log_px.filter(|h| h.is_finite() && *h > 0.0) {
            // `kode/git_log/root` includes filter bar (~32px) + pagination footer (~28px) + padding.
            // Use the actual ~28px rendered commit row pitch so the final Bezier dot never touches the pagination footer.
            let usable = (h - 72.0).max(28.0);
            return (usable / 28.0).floor().max(1.0) as usize;
        }
        let bottom_h = match drawer {
            DrawerMode::Hidden => 332.0,
            DrawerMode::Split => split_bottom_height(viewport_height, diff_toolbar),
            DrawerMode::FullBody => (viewport_height - 66.0).max(240.0),
        };
        super::super::GitLogController::visible_graph_rows_for(bottom_h).max(1)
    }

    /// Computes visible 22px terminal rows from real committed `kode/terminal/root` height.
    #[must_use]
    pub(crate) fn terminal_visible_rows(
        self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        area: DockArea,
    ) -> usize {
        if !viewport_height.is_finite() {
            return 0;
        }
        let body_height = if let Some(h) = self.terminal_px.filter(|h| h.is_finite() && *h > 0.0) {
            // `kode/terminal/root` sits below the 32px dock header; reserve tabs + status + pad.
            h - (TERMINAL_CHROME_OVERHEAD_PX - 32.0)
        } else if area != DockArea::Bottom {
            let bottom_h = if drawer == DrawerMode::Split {
                split_bottom_height(viewport_height, diff_toolbar)
            } else {
                0.0
            };
            let diff_extra = if drawer == DrawerMode::Split && diff_toolbar {
                DIFF_TOOLBAR_HEIGHT_PX
            } else {
                0.0
            };
            viewport_height
                - TOP_BAR
                - STATUSBAR_HEIGHT_PX
                - VERTICAL_CHROME_GAPS_PX
                - bottom_h
                - diff_extra
                - TERMINAL_CHROME_OVERHEAD_PX
        } else if drawer == DrawerMode::Hidden {
            return 0;
        } else if drawer == DrawerMode::FullBody {
            viewport_height - TOP_BAR - STATUSBAR_HEIGHT_PX - TERMINAL_CHROME_OVERHEAD_PX
        } else {
            split_bottom_height(viewport_height, diff_toolbar) - TERMINAL_CHROME_OVERHEAD_PX
        };
        if body_height < TERMINAL_ROW_HEIGHT_PX {
            return 0;
        }
        uniform_visible_count(body_height, TERMINAL_ROW_HEIGHT_PX)
    }
}

fn query_h(ctx: &EventCtx<'_>, name: &str) -> Option<f32> {
    ctx.committed_viewport_height(LocalNodeKey::semantic(NodeKey::from_str(name)))
        .map(|h| h.0)
        .filter(|h| h.is_finite() && *h > 0.0)
}

/// Reads the committed laid-out width of `name` in logical `Px` for exact column math.
fn query_w(ctx: &EventCtx<'_>, name: &str) -> Option<f32> {
    ctx.node_bounds(LocalNodeKey::semantic(NodeKey::from_str(name)))
        .map(|bounds| bounds.size.width.0)
        .filter(|w| w.is_finite() && *w > 0.0)
}

/// Updates a committed width slot, returning `true` when it moved beyond the epsilon.
fn update_width(slot: &mut Option<f32>, next: Option<f32>) -> bool {
    let Some(new_val) = next else {
        return false;
    };
    let changed = slot.is_none_or(|old| (old - new_val).abs() >= HEIGHT_CHANGE_EPS_PX);
    if changed {
        *slot = Some(new_val);
    }
    changed
}

fn update_height(slot: &mut Option<f32>, next: Option<f32>) -> bool {
    let Some(new_val) = next else {
        return false;
    };
    let changed = slot.is_none_or(|old| (old - new_val).abs() >= HEIGHT_CHANGE_EPS_PX);
    if changed {
        *slot = Some(new_val);
    }
    changed
}

fn uniform_visible_count(inner_px: f32, row_height_px: f32) -> usize {
    if !inner_px.is_finite()
        || inner_px <= 0.0
        || !row_height_px.is_finite()
        || row_height_px <= 0.0
    {
        return 0;
    }
    let win = UniformList::new(100_000, Px(row_height_px))
        .with_overscan(0)
        .window(Some(Px(inner_px)), Px(0.0), 1);
    win.range().len().max(1)
}

fn fallback_side_body_px(
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
    header_overhead_px: f32,
) -> f32 {
    let bottom_h = if drawer == DrawerMode::Split {
        split_bottom_height(viewport_height, diff_toolbar)
    } else {
        0.0
    };
    let diff_extra = if drawer == DrawerMode::Split && diff_toolbar {
        DIFF_TOOLBAR_HEIGHT_PX
    } else {
        0.0
    };
    (viewport_height
        - TOP_BAR
        - STATUSBAR_HEIGHT_PX
        - VERTICAL_CHROME_GAPS_PX
        - bottom_h
        - diff_extra
        - header_overhead_px)
        .max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_visible_lines_fills_full_viewport_with_22px_rows() {
        let default_h = CommittedPaneHeights::default();
        // 820px window hidden drawer -> 712px usable -> 44 full 16px rows without a partial tail.
        assert_eq!(
            default_h.editor_visible_lines(820.0, DrawerMode::Hidden, false),
            44
        );

        // Real committed height of 720px yields 44 full 16px rows directly.
        let committed = CommittedPaneHeights {
            editor_surface_px: Some(720.0),
            ..CommittedPaneHeights::default()
        };
        assert_eq!(
            committed.editor_visible_lines(600.0, DrawerMode::Split, false),
            44
        );

        // Tall 1000px committed surface expands dynamically without any 28-line or 48-line cap.
        let tall = CommittedPaneHeights {
            editor_surface_px: Some(1000.0),
            terminal_px: Some(1200.0),
            ..CommittedPaneHeights::default()
        };
        assert_eq!(
            tall.editor_visible_lines(820.0, DrawerMode::Hidden, false),
            62
        );
        assert!(tall.terminal_visible_rows(820.0, DrawerMode::Split, false, DockArea::Bottom) > 48);
    }

    #[test]
    fn side_panels_respect_committed_container_height_over_window_fallback() {
        let heights = CommittedPaneHeights {
            explorer_tree_px: Some(520.0),
            outline_px: Some(300.0),
            ..CommittedPaneHeights::default()
        };
        assert_eq!(
            heights.side_panel_visible_rows(
                heights.explorer_tree_px,
                820.0,
                DrawerMode::Hidden,
                false,
                0.0,
                26.0
            ),
            20
        );
        assert_eq!(
            heights.side_panel_visible_rows(
                heights.outline_px,
                820.0,
                DrawerMode::Hidden,
                false,
                40.0,
                26.0
            ),
            10
        );
    }

    #[test]
    fn editor_visible_lines_scales_with_font_tier_row_height() {
        let committed = CommittedPaneHeights {
            editor_surface_px: Some(720.0),
            ..CommittedPaneHeights::default()
        };
        assert_eq!(
            committed.editor_visible_lines_with_row_height(820.0, DrawerMode::Hidden, false, 16.0),
            44
        );
        // 712px inner height / 22px = 32 whole rows; the 0.36 tail row must never be emitted.
        assert_eq!(
            committed.editor_visible_lines_with_row_height(820.0, DrawerMode::Hidden, false, 22.0),
            32
        );
    }

    #[test]
    fn split_drawer_never_emits_partial_bottom_editor_line() {
        for surface_h in [180.0_f32, 404.6, 720.0, 999.5] {
            let committed = CommittedPaneHeights {
                editor_surface_px: Some(surface_h),
                ..CommittedPaneHeights::default()
            };
            for row_h in [16.0_f32, 20.0, 22.0, 25.0] {
                let lines = committed.editor_visible_lines_with_row_height(
                    820.0,
                    DrawerMode::Split,
                    false,
                    row_h,
                );
                let usable = (surface_h - EDITOR_SURFACE_PADDING_PX).max(0.0);
                assert_eq!(lines, (usable / row_h).floor() as u64);
                assert!(lines as f32 * row_h <= usable + 1e-3);
            }
        }
        let fallback = CommittedPaneHeights::default();
        let lines =
            fallback.editor_visible_lines_with_row_height(820.0, DrawerMode::Split, false, 20.0);
        let usable = 820.0
            - TOP_BAR
            - STATUSBAR_HEIGHT_PX
            - TABBAR_HEIGHT_PX
            - EDITOR_SURFACE_PADDING_PX
            - VERTICAL_CHROME_GAPS_PX
            - split_bottom_height(820.0, false)
            - SPLITTER_HIT_PX;
        assert_eq!(lines, (usable / 20.0).floor() as u64);
        assert!(lines as f32 * 20.0 <= usable + 1e-3);
    }
}
