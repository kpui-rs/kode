// @author kongweiguang

//! Non-destructive bottom-drawer height clamping and responsive dock visibility rules.

use super::DockState;
use crate::workbench_app::geometry::{
    EDITOR_MIN_H, PANEL_GAP, STATUS_HEIGHT, TAB_HEIGHT, TERMINAL_DEFAULT, TERMINAL_MIN, TOP_BAR,
};

pub(crate) const STATUSBAR_HEIGHT_PX: f32 = STATUS_HEIGHT;
pub(crate) const TABBAR_HEIGHT_PX: f32 = TAB_HEIGHT;
pub(crate) const EDITOR_SURFACE_PAD_TOP_PX: f32 = 8.0;
pub(crate) const EDITOR_SURFACE_PAD_BOTTOM_PX: f32 = 8.0;
pub(crate) const EDITOR_LINE_HEIGHT_PX: f32 = 25.0;
pub(crate) const MAX_BOTTOM_HEIGHT_PX: f32 = 600.0;
pub(crate) const DIFF_TOOLBAR_HEIGHT_PX: f32 = 34.0;
pub(crate) const VERTICAL_CHROME_GAPS_PX: f32 = PANEL_GAP * 2.0;
pub(crate) const NARROW_COLLAPSE_WIDTH_PX: f32 = 540.0;
pub(crate) const SINGLE_DOCK_WIDTH_PX: f32 = 860.0;

/// Bottom drawer layout mode.
///
/// Auto-hiding the editor (`FullBody`) is retired in Kode v5 so the editor always keeps
/// at least `EDITOR_MIN_H` (96px) visible even at the minimum `420x300` window size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawerMode {
    Hidden,
    Split,
    #[allow(
        dead_code,
        reason = "Retained as variant for exhaustiveness until Wave D/C3 callers finish migrating"
    )]
    FullBody,
}

/// Returns the minimum viewport height required to display both editor and bottom dock.
#[cfg(test)]
pub(crate) const fn drawer_threshold(diff_toolbar_active: bool) -> f32 {
    let base = TOP_BAR + STATUS_HEIGHT + VERTICAL_CHROME_GAPS_PX + PANEL_GAP + EDITOR_MIN_H + TERMINAL_MIN;
    if diff_toolbar_active {
        base + DIFF_TOOLBAR_HEIGHT_PX
    } else {
        base
    }
}

/// Selects hidden or split drawer presentation; never hides the center editor automatically.
pub(crate) fn drawer_mode(
    _viewport_height: f32,
    bottom: DockState,
    _diff_toolbar_active: bool,
) -> DrawerMode {
    if !bottom.open {
        DrawerMode::Hidden
    } else {
        DrawerMode::Split
    }
}

/// Returns a clamped continuous split-mode bottom height preserving `EDITOR_MIN_H`.
pub(crate) fn split_bottom_height(viewport_height: f32, diff_toolbar_active: bool) -> f32 {
    if !viewport_height.is_finite() {
        return TERMINAL_DEFAULT;
    }
    let diff_extra = if diff_toolbar_active {
        DIFF_TOOLBAR_HEIGHT_PX
    } else {
        0.0
    };
    let inner_h = (viewport_height - TOP_BAR - STATUS_HEIGHT - VERTICAL_CHROME_GAPS_PX).max(0.0);
    let max_h = (inner_h - PANEL_GAP - EDITOR_MIN_H - diff_extra).max(0.0);
    if max_h < TERMINAL_MIN {
        max_h
    } else {
        TERMINAL_DEFAULT.clamp(TERMINAL_MIN, max_h.min(MAX_BOTTOM_HEIGHT_PX))
    }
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

/// Transitional row-count estimator retained only for `WP-CORE-3a` panel callers.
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
        - TOP_BAR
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
    use crate::workbench_app::shell_state::PanelId;

    #[test]
    fn drawer_never_hides_editor_and_clamps_smoothly() {
        let open = DockState {
            open: true,
            active: PanelId::Git,
        };
        assert_eq!(drawer_mode(300.0, open, false), DrawerMode::Split);
        assert_eq!(drawer_mode(480.0, open, false), DrawerMode::Split);
        assert_eq!(drawer_mode(820.0, open, false), DrawerMode::Split);
        assert_eq!(drawer_mode(540.0, open, true), DrawerMode::Split);
        let closed = DockState {
            open: false,
            active: PanelId::Git,
        };
        assert_eq!(drawer_mode(820.0, closed, false), DrawerMode::Hidden);
        let bottom_300 = split_bottom_height(300.0, false);
        let inner_300 = 300.0 - TOP_BAR - STATUS_HEIGHT - VERTICAL_CHROME_GAPS_PX;
        assert!(inner_300 - PANEL_GAP - bottom_300 >= EDITOR_MIN_H);
        assert_eq!(split_bottom_height(820.0, false), TERMINAL_DEFAULT);
        assert!(drawer_threshold(true) > drawer_threshold(false));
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
        assert_eq!(effective_side_docks(420.0, left_only), none);
        assert_eq!(effective_side_docks(420.0, both), none);
        assert_eq!(effective_side_docks(720.0, both), left_only);
        assert_eq!(effective_side_docks(720.0, left_only), left_only);
        assert_eq!(effective_side_docks(1280.0, both), both);
    }
}
