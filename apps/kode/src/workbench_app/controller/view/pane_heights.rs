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
    EDITOR_ACTUAL_ROW_HEIGHT_PX, HEIGHT_CHANGE_EPS_PX, TERMINAL_CHROME_OVERHEAD_PX,
    TERMINAL_ROW_HEIGHT_PX,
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
    #[cfg(test)]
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

    /// Returns the committed editor surface height in logical pixels, falling back to
    /// window geometry minus fixed chrome bars when layout has not committed yet.
    #[must_use]
    pub(crate) fn editor_surface_height_px(
        self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
    ) -> f32 {
        if !viewport_height.is_finite() {
            return 0.0;
        }
        self.editor_surface_px
            .filter(|h| h.is_finite() && *h > 0.0)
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
                    + VERTICAL_CHROME_GAPS_PX
                    + bottom_h
                    + splitter_h
                    + diff_extra;
                (viewport_height - reserved).max(0.0)
            })
    }

    /// Computes visible editor line count covering the entire surface for a live font-tier row height.
    #[must_use]
    pub(crate) fn editor_visible_lines_with_row_height(
        self,
        viewport_height: f32,
        drawer: DrawerMode,
        diff_toolbar: bool,
        row_height_px: f32,
    ) -> u64 {
        let surface_px = self.editor_surface_height_px(viewport_height, drawer, diff_toolbar);
        if surface_px <= 0.0 {
            return 0;
        }
        let row_h = if row_height_px.is_finite() && row_height_px > 0.0 {
            row_height_px
        } else {
            EDITOR_ACTUAL_ROW_HEIGHT_PX
        };
        // Ceil so code rows always cover the full surface height down to the bottom edge;
        // `Overflow::Hidden` on the surface and lines column clips any partial tail row cleanly.
        (surface_px / row_h).ceil().max(0.0) as u64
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
        if !viewport_height.is_finite() || row_height_px <= 0.0 {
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
        // 820px window hidden drawer -> 720px surface -> 45 16px rows edge-to-edge.
        assert_eq!(
            default_h.editor_visible_lines(820.0, DrawerMode::Hidden, false),
            45
        );

        // Real committed height of 720px yields 45 16px rows directly.
        let committed = CommittedPaneHeights {
            editor_surface_px: Some(720.0),
            ..CommittedPaneHeights::default()
        };
        assert_eq!(
            committed.editor_visible_lines(600.0, DrawerMode::Split, false),
            45
        );

        // Tall 1000px committed surface expands dynamically without any 28-line or 48-line cap.
        let tall = CommittedPaneHeights {
            editor_surface_px: Some(1000.0),
            terminal_px: Some(1200.0),
            ..CommittedPaneHeights::default()
        };
        assert_eq!(
            tall.editor_visible_lines(820.0, DrawerMode::Hidden, false),
            63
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
            45
        );
        // 720px surface / 22px = 32.73 -> ceil yields 33 rows covering 726px >= 720px.
        assert_eq!(
            committed.editor_visible_lines_with_row_height(820.0, DrawerMode::Hidden, false, 22.0),
            33
        );
    }

    #[test]
    fn viewport_matrix_leaves_zero_bottom_void_across_fonts_zoom_heights_and_docks() {
        use crate::workbench_app::shell_state::code_font_line_height_px;
        let fonts = [11_u8, 12, 13, 14, 16, 20];
        let zooms = [90_u8, 100, 125];
        let heights = [820.0_f32, 900.0, 1080.0];
        let drawers = [DrawerMode::Hidden, DrawerMode::Split];
        let base = CommittedPaneHeights::default();
        for base_font in fonts {
            for zoom in zooms {
                let effective = (f32::from(base_font) * (f32::from(zoom) / 100.0))
                    .round()
                    .clamp(9.0, 28.0) as u8;
                let row_h = f32::from(code_font_line_height_px(effective));
                for win_h in heights {
                    for drawer in drawers {
                        for diff_tb in [false, true] {
                            let surface_h = base.editor_surface_height_px(win_h, drawer, diff_tb);
                            let lines = base.editor_visible_lines_with_row_height(
                                win_h, drawer, diff_tb, row_h,
                            );
                            assert!(
                                lines as f32 * row_h >= surface_h,
                                "void detected: font={effective} row_h={row_h} win_h={win_h} drawer={drawer:?} diff={diff_tb} lines={lines} surface_h={surface_h}"
                            );
                            assert!((lines as f32 * row_h) - surface_h < row_h);
                        }
                    }
                }
            }
        }
        // Regression check for the exact reported 13px bug (20px rows on ~740px surface).
        let bug = CommittedPaneHeights {
            editor_surface_px: Some(740.0),
            ..CommittedPaneHeights::default()
        };
        assert_eq!(
            bug.editor_visible_lines_with_row_height(820.0, DrawerMode::Hidden, false, 20.0),
            37
        );
    }
}
