// @author kongweiguang

//! Exact dynamic bottom-drawer threshold and layout-mode selection.

use super::DockState;

/// Bottom drawer layout after applying the dynamic height threshold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawerMode {
    Hidden,
    Split,
    FullBody,
}

/// Computes the exact v7 threshold: 512px normally and 546px with a Diff toolbar.
pub(crate) const fn drawer_threshold(diff_toolbar_active: bool) -> f32 {
    let base = 40.0 + 26.0 + 34.0 + 16.0 + 12.0 * 22.0 + 12.0 + 120.0;
    if diff_toolbar_active {
        base + 34.0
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
    }
}
