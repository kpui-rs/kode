// @author kongweiguang
#![deny(unsafe_code)]

//! Winc-style edge drop-zone math (10% clamped to `32..=96 px`) for drag-to-split tabs.

use kpui::dock::SplitAxis;
use kpui::types::{Point, Px, Rect};

/// Edge band proportion of pane width/height triggering automatic split on drop.
pub(crate) const DROP_EDGE_RATIO: f32 = 0.10;
/// Minimum edge drop band width/height in logical pixels.
pub(crate) const DROP_EDGE_MIN_PX: f32 = 32.0;
/// Maximum edge drop band width/height in logical pixels.
pub(crate) const DROP_EDGE_MAX_PX: f32 = 96.0;

/// Resolved target when releasing a dragged tab over an editor pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TabDropTarget {
    /// Insert into `pane_id`'s tab bar at `insert_at` (or reorder when `pane_id == source_pane`).
    IntoTabBar { pane_id: u32, insert_at: usize },
    /// Move into the body of `pane_id` (no split).
    IntoPane { pane_id: u32 },
    /// Split `pane_id` along `axis` (`before == true` places new pane left/top).
    Split {
        pane_id: u32,
        axis: SplitAxis,
        before: bool,
        preview_rect: Rect<Px>,
    },
}

/// Computes the edge band thickness for a pane extent `len_px` (10%, clamped to `32..=96 px`,
/// never exceeding half the pane).
#[must_use]
pub(crate) fn compute_drop_edge_band(len_px: f32) -> f32 {
    if !len_px.is_finite() || len_px <= 0.0 {
        return 0.0;
    }
    (len_px * DROP_EDGE_RATIO)
        .clamp(DROP_EDGE_MIN_PX, DROP_EDGE_MAX_PX)
        .min(len_px * 0.5)
}

/// Computes the 50% translucent drop-preview rectangle for splitting `pane_rect`.
#[must_use]
pub(crate) fn compute_split_preview_rect(
    pane_rect: Rect<Px>,
    axis: SplitAxis,
    before: bool,
) -> Rect<Px> {
    let x = pane_rect.origin.x.0;
    let y = pane_rect.origin.y.0;
    let w = pane_rect.size.width.0.max(0.0);
    let h = pane_rect.size.height.0.max(0.0);
    match (axis, before) {
        (SplitAxis::Horizontal, true) => Rect::from_xywh(x, y, (w * 0.5).round(), h),
        (SplitAxis::Horizontal, false) => {
            let hw = (w * 0.5).round();
            Rect::from_xywh(x + w - hw, y, hw, h)
        }
        (SplitAxis::Vertical, true) => Rect::from_xywh(x, y, w, (h * 0.5).round()),
        (SplitAxis::Vertical, false) => {
            let hh = (h * 0.5).round();
            Rect::from_xywh(x, y + h - hh, w, hh)
        }
        _ => pane_rect,
    }
}

/// Resolves a pointer drop over `pane_rect` into tab-bar insert, body move, or edge auto-split.
#[must_use]
pub(crate) fn resolve_pane_drop_target(
    pane_id: u32,
    pane_rect: Rect<Px>,
    tabbar_bottom_y: f32,
    pt: Point<Px>,
    source_pane: u32,
    source_tab_count: usize,
    insert_at: usize,
) -> Option<TabDropTarget> {
    let x = pt.x.0;
    let y = pt.y.0;
    let rx = pane_rect.origin.x.0;
    let ry = pane_rect.origin.y.0;
    let rw = pane_rect.size.width.0;
    let rh = pane_rect.size.height.0;
    if x < rx || x >= rx + rw || y < ry || y >= ry + rh {
        return None;
    }
    if y < tabbar_bottom_y {
        return Some(TabDropTarget::IntoTabBar { pane_id, insert_at });
    }
    let body_top = tabbar_bottom_y.max(ry);
    let body_h = (ry + rh - body_top).max(0.0);
    let across = compute_drop_edge_band(rw);
    let down = compute_drop_edge_band(body_h);
    let edges = [
        (x - rx, across, SplitAxis::Horizontal, true),
        (rx + rw - x, across, SplitAxis::Horizontal, false),
        (y - body_top, down, SplitAxis::Vertical, true),
        (ry + rh - y, down, SplitAxis::Vertical, false),
    ];
    let edge = edges
        .into_iter()
        .filter(|&(dist, band, ..)| dist < band)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(.., axis, before)| (axis, before));
    if let Some((axis, before)) = edge {
        // Dragging the only tab in a pane onto its own edge is a no-op.
        if pane_id == source_pane && source_tab_count <= 1 {
            return None;
        }
        return Some(TabDropTarget::Split {
            pane_id,
            axis,
            before,
            preview_rect: compute_split_preview_rect(pane_rect, axis, before),
        });
    }
    (pane_id != source_pane).then_some(TabDropTarget::IntoPane { pane_id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::tabs_state::drag_scroll::{
        DragPaneCandidate, TabDragOutcome, TabDragReorderState,
    };

    #[test]
    fn drop_edge_band_clamps_10_percent_between_32_and_96_px() {
        assert_eq!(compute_drop_edge_band(0.0), 0.0);
        assert_eq!(compute_drop_edge_band(f32::NAN), 0.0);
        assert_eq!(compute_drop_edge_band(200.0), 32.0);
        assert_eq!(compute_drop_edge_band(500.0), 50.0);
        assert_eq!(compute_drop_edge_band(1600.0), 96.0);
        assert_eq!(compute_drop_edge_band(40.0), 20.0);
    }

    #[test]
    fn tab_drag_resolves_reorder_cross_pane_move_and_edge_auto_split() {
        let p0 = Rect::from_xywh(0.0, 0.0, 500.0, 400.0);
        let p1 = Rect::from_xywh(501.0, 0.0, 500.0, 400.0);
        let cands = [
            DragPaneCandidate {
                pane_id: 0,
                rect: p0,
                tabbar_bottom_y: 36.0,
                tab_count: 2,
                insert_at: 1,
            },
            DragPaneCandidate {
                pane_id: 1,
                rect: p1,
                tabbar_bottom_y: 36.0,
                tab_count: 1,
                insert_at: 0,
            },
        ];

        // Same-pane tab-bar reorder.
        let mut drag = TabDragReorderState::begin(0, 10.0, 18.0, 0);
        drag.active = true;
        drag.pointer_x = 120.0;
        drag.pointer_y = 18.0;
        assert_eq!(
            drag.resolve_drop(0, 2, &cands),
            TabDragOutcome::ReorderSamePane {
                pane_id: 0,
                from: 0,
                to: 1,
            }
        );

        // Cross-pane drop onto pane 1 body moves tab cleanly.
        drag.pointer_x = 750.0;
        drag.pointer_y = 200.0;
        assert_eq!(
            drag.resolve_drop(0, 2, &cands),
            TabDragOutcome::MoveToPane {
                source_pane: 0,
                source_index: 0,
                target_pane: 1,
                insert_at: None,
            }
        );

        // Right edge (within 50px band of 500px pane) auto-splits horizontally.
        drag.pointer_x = 480.0;
        drag.pointer_y = 200.0;
        assert_eq!(
            drag.resolve_drop(0, 2, &cands),
            TabDragOutcome::SplitEdge {
                source_pane: 0,
                source_index: 0,
                target_pane: 0,
                axis: SplitAxis::Horizontal,
                before: false,
            }
        );

        // Dragging the sole tab onto its own edge is a safe no-op.
        assert_eq!(drag.resolve_drop(0, 1, &cands), TabDragOutcome::Cancel);

        // Bottom edge auto-splits vertically.
        drag.pointer_x = 250.0;
        drag.pointer_y = 390.0;
        assert_eq!(
            drag.resolve_drop(0, 2, &cands),
            TabDragOutcome::SplitEdge {
                source_pane: 0,
                source_index: 0,
                target_pane: 0,
                axis: SplitAxis::Vertical,
                before: false,
            }
        );
    }
}
