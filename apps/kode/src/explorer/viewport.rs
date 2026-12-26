// @author kongweiguang
#![deny(unsafe_code)]

//! Shared Explorer viewport geometry for slicing, scrolling, reveal, and scrollbar layout.

use crate::workbench_app::controller::CommittedPaneHeights;
use crate::workbench_app::shell_state::DrawerMode;

/// The inline filter uses the editor rename-input style, whose fixed height is 22 logical pixels.
const FILTER_BAR_HEIGHT_PX: f32 = 22.0;

/// Returns the space consumed above the rows, independent of whether the query is empty.
pub(crate) fn filter_height_px(filter_open: bool) -> f32 {
    if filter_open {
        FILTER_BAR_HEIGHT_PX
    } else {
        0.0
    }
}

/// Calculates the row budget after reserving the filter bar in committed and fallback geometry.
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "The independent toolbar and filter flags both affect viewport geometry"
)]
pub(crate) fn visible_rows(
    heights: CommittedPaneHeights,
    viewport_height: f32,
    drawer: DrawerMode,
    diff_toolbar: bool,
    filter_open: bool,
) -> usize {
    let filter = filter_height_px(filter_open);
    let committed = heights
        .explorer_tree_px
        .is_some_and(|height| height.is_finite() && height > 0.0);
    let overhead = if committed { filter } else { 40.0 + filter };
    heights.side_panel_visible_rows(
        heights.explorer_tree_px,
        viewport_height,
        drawer,
        diff_toolbar,
        overhead,
        crate::theme::metrics::TREE_ROW,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_height_is_reserved_for_committed_and_fallback_viewports() {
        let committed = CommittedPaneHeights {
            explorer_tree_px: Some(220.0),
            ..Default::default()
        };
        assert_eq!(
            visible_rows(committed, 820.0, DrawerMode::Hidden, false, false),
            10
        );
        assert_eq!(
            visible_rows(committed, 820.0, DrawerMode::Hidden, false, true),
            9
        );
        let committed = CommittedPaneHeights {
            explorer_tree_px: Some(242.0),
            ..Default::default()
        };
        assert_eq!(
            visible_rows(committed, 820.0, DrawerMode::Hidden, false, false),
            11
        );
        assert_eq!(
            visible_rows(committed, 820.0, DrawerMode::Hidden, false, true),
            10
        );
        let fallback = CommittedPaneHeights::default();
        assert!(
            visible_rows(fallback, 820.0, DrawerMode::Hidden, false, true)
                < visible_rows(fallback, 820.0, DrawerMode::Hidden, false, false)
        );
    }
}
