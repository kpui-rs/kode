// @author kongweiguang

//! Exact dynamic bottom-drawer threshold, height quantization, and narrow-width dock rules.

use super::DockState;

pub(crate) const TOPBAR_HEIGHT_PX: f32 = 40.0;
pub(crate) const STATUSBAR_HEIGHT_PX: f32 = 26.0;
pub(crate) const TABBAR_HEIGHT_PX: f32 = 34.0;
pub(crate) const EDITOR_SURFACE_PAD_TOP_PX: f32 = 8.0;
pub(crate) const EDITOR_SURFACE_PAD_BOTTOM_PX: f32 = 8.0;
pub(crate) const EDITOR_LINE_HEIGHT_PX: f32 = 22.0;
pub(crate) const MIN_EDITOR_LINES: f32 = 12.0;
pub(crate) const MIN_BOTTOM_HEIGHT_PX: f32 = 120.0;
pub(crate) const MAX_BOTTOM_HEIGHT_PX: f32 = 274.0;
pub(crate) const DIFF_TOOLBAR_HEIGHT_PX: f32 = 34.0;
pub(crate) const VERTICAL_CHROME_GAPS_PX: f32 = 12.0;
pub(crate) const NARROW_COLLAPSE_WIDTH_PX: f32 = 680.0;
pub(crate) const SINGLE_DOCK_WIDTH_PX: f32 = 860.0;

/// Quantized split-mode bottom heights registered as styles so geometry stays consistent.
pub(crate) const SPLIT_HEIGHT_TIERS: [f32; 4] = [120.0, 172.0, 224.0, 274.0];

/// Bottom drawer layout after applying the dynamic height threshold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawerMode {
    Hidden,
    Split,
    FullBody,
}

/// Computes the exact v7 threshold: 512px normally and 546px with a Diff toolbar.
pub(crate) const fn drawer_threshold(diff_toolbar_active: bool) -> f32 {
    let base = TOPBAR_HEIGHT_PX
        + STATUSBAR_HEIGHT_PX
        + TABBAR_HEIGHT_PX
        + 16.0
        + MIN_EDITOR_LINES * EDITOR_LINE_HEIGHT_PX
        + VERTICAL_CHROME_GAPS_PX
        + MIN_BOTTOM_HEIGHT_PX;
    if diff_toolbar_active {
        base + DIFF_TOOLBAR_HEIGHT_PX
    } else {
        base
    }
}

/// Selects hidden, normal split, or full-body drawer presentation for one viewport.
pub(crate) fn drawer_mode(
    viewport_height: f32,
    bottom: DockState,
    diff_toolbar_active: bool,
) -> DrawerMode {
    if !bottom.open {
        DrawerMode::Hidden
    } else if viewport_height < drawer_threshold(diff_toolbar_active) {
        DrawerMode::FullBody
    } else {
        DrawerMode::Split
    }
}

/// Returns the largest registered split height that still guarantees 12 visible editor lines.
pub(crate) fn split_bottom_height(viewport_height: f32, diff_toolbar_active: bool) -> f32 {
    let diff_extra = if diff_toolbar_active {
        DIFF_TOOLBAR_HEIGHT_PX
    } else {
        0.0
    };
    let reserved = TOPBAR_HEIGHT_PX
        + STATUSBAR_HEIGHT_PX
        + TABBAR_HEIGHT_PX
        + 16.0
        + MIN_EDITOR_LINES * EDITOR_LINE_HEIGHT_PX
        + VERTICAL_CHROME_GAPS_PX
        + diff_extra;
    let budget = (viewport_height - reserved).clamp(MIN_BOTTOM_HEIGHT_PX, MAX_BOTTOM_HEIGHT_PX);
    let mut chosen = SPLIT_HEIGHT_TIERS[0];
    for tier in SPLIT_HEIGHT_TIERS {
        if tier <= budget {
            chosen = tier;
        }
    }
    chosen
}

/// Returns the index in `SPLIT_HEIGHT_TIERS` matching `split_bottom_height`.
pub(crate) fn split_bottom_tier(viewport_height: f32, diff_toolbar_active: bool) -> usize {
    let target = split_bottom_height(viewport_height, diff_toolbar_active);
    SPLIT_HEIGHT_TIERS
        .iter()
        .position(|tier| (*tier - target).abs() < 0.5)
        .unwrap_or(0)
}

/// Visibility flags for the left and right inline side docks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SideDockVisibility {
    pub(crate) left: bool,
    pub(crate) right: bool,
}

/// Determines which side docks fit inline alongside a usable editor width.
pub(crate) fn effective_side_docks(
    viewport_width: f32,
    requested: SideDockVisibility,
) -> SideDockVisibility {
    if !viewport_width.is_finite() || viewport_width < NARROW_COLLAPSE_WIDTH_PX {
        return SideDockVisibility {
            left: false,
            right: false,
        };
    }
    if requested.left && requested.right && viewport_width < SINGLE_DOCK_WIDTH_PX {
        return SideDockVisibility {
            left: true,
            right: false,
        };
    }
    requested
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::shell_state::PanelId;

    #[test]
    fn drawer_threshold_switches_at_exact_v7_boundary() {
        let open = DockState {
            open: true,
            active: PanelId::Git,
        };
        assert_eq!(drawer_threshold(false), 512.0);
        assert_eq!(drawer_threshold(true), 546.0);
        assert_eq!(drawer_mode(480.0, open, false), DrawerMode::FullBody);
        assert_eq!(drawer_mode(511.0, open, false), DrawerMode::FullBody);
        assert_eq!(drawer_mode(512.0, open, false), DrawerMode::Split);
        assert_eq!(drawer_mode(600.0, open, false), DrawerMode::Split);
        assert_eq!(drawer_mode(540.0, open, true), DrawerMode::FullBody);
        assert_eq!(drawer_mode(546.0, open, true), DrawerMode::Split);
        assert_eq!(split_bottom_height(512.0, false), 120.0);
        assert_eq!(split_bottom_height(546.0, true), 120.0);
        assert_eq!(split_bottom_height(900.0, false), 274.0);
    }

    #[test]
    fn narrow_viewports_collapse_side_docks_to_protect_editor() {
        let left_only = SideDockVisibility {
            left: true,
            right: false,
        };
        let both = SideDockVisibility {
            left: true,
            right: true,
        };
        let none = SideDockVisibility {
            left: false,
            right: false,
        };
        assert_eq!(effective_side_docks(480.0, left_only), none);
        assert_eq!(effective_side_docks(480.0, both), none);
        assert_eq!(effective_side_docks(720.0, both), left_only);
        assert_eq!(effective_side_docks(720.0, left_only), left_only);
        assert_eq!(effective_side_docks(1440.0, both), both);
    }

    #[test]
    fn p1_07_fractional_125_dpi_heights_preserve_twelve_visible_rows() {
        let fixed_chrome = TOPBAR_HEIGHT_PX
            + STATUSBAR_HEIGHT_PX
            + TABBAR_HEIGHT_PX
            + EDITOR_SURFACE_PAD_TOP_PX
            + EDITOR_SURFACE_PAD_BOTTOM_PX
            + VERTICAL_CHROME_GAPS_PX;
        for height in [664.8_f32, 665.6_f32, 666.4_f32] {
            let bottom = split_bottom_height(height, false);
            let editor_height = height - fixed_chrome - bottom;
            let visible_rows = (editor_height / EDITOR_LINE_HEIGHT_PX).floor();
            assert!(
                visible_rows >= 12.0,
                "height {height} selected bottom {bottom} leaving only {visible_rows} rows"
            );
        }
        for height in [698.8_f32, 699.6_f32, 700.4_f32] {
            let bottom = split_bottom_height(height, true);
            let editor_height = height - fixed_chrome - DIFF_TOOLBAR_HEIGHT_PX - bottom;
            let visible_rows = (editor_height / EDITOR_LINE_HEIGHT_PX).floor();
            assert!(
                visible_rows >= 12.0,
                "diff height {height} selected bottom {bottom} leaving only {visible_rows} rows"
            );
        }
    }
}
