// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "WP-C3 drag reorder, inline rename, scroll fade, and tab title helpers"
)]

//! Drag reorder state, inline rename draft, edge-fade scroll tracking, and title disambiguation.

use std::path::Path;

use super::{
    TAB_DETACH_OUTSIDE_WINDOW_PX, TAB_DRAG_DETACH_VERTICAL_PX, TAB_DRAG_REORDER_THRESHOLD_PX,
    TAB_EDGE_FADE_PX, TAB_MAX_WIDTH_PX, TAB_MIN_WIDTH_PX, TAB_REORDER_SLIDE_MS, TabMeta,
};
use kpui::dock::SplitAxis;
use kpui::types::{Point, Px, Rect};

/// Resolved action emitted when the user releases an active tab drag gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabDragOutcome {
    Cancel,
    ReorderSamePane {
        pane_id: u32,
        from: usize,
        to: usize,
    },
    MoveToPane {
        source_pane: u32,
        source_index: usize,
        target_pane: u32,
        insert_at: Option<usize>,
    },
    SplitEdge {
        source_pane: u32,
        source_index: usize,
        target_pane: u32,
        axis: SplitAxis,
        before: bool,
    },
}

/// Geometry descriptor for one candidate drop pane during tab dragging.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DragPaneCandidate {
    pub(crate) pane_id: u32,
    pub(crate) rect: Rect<Px>,
    pub(crate) tabbar_bottom_y: f32,
    pub(crate) tab_count: usize,
    pub(crate) insert_at: usize,
}

impl TabDragReorderState {
    /// Starts a tab drag gesture inside `source_index` at `(origin_x, origin_y)`.
    #[must_use]
    pub(crate) const fn begin(
        source_index: usize,
        origin_x: f32,
        origin_y: f32,
        started_ms: u64,
    ) -> Self {
        Self {
            source_index,
            target_index: source_index,
            origin_x,
            origin_y,
            pointer_x: origin_x,
            pointer_y: origin_y,
            active: false,
            detach_to_split: false,
            detach_to_window: false,
            slide_started_ms: started_ms,
        }
    }

    /// Classifies a drag release across candidate panes (same-pane reorder, cross-pane move,
    /// or 10% edge drop-zone auto-split).
    #[must_use]
    pub(crate) fn resolve_drop(
        &self,
        source_pane: u32,
        source_tab_count: usize,
        candidates: &[DragPaneCandidate],
    ) -> TabDragOutcome {
        if !self.active {
            return TabDragOutcome::Cancel;
        }
        let pt = Point::new(Px(self.pointer_x), Px(self.pointer_y));
        for cand in candidates {
            let Some(target) = super::dock_panes::resolve_pane_drop_target(
                cand.pane_id,
                cand.rect,
                cand.tabbar_bottom_y,
                pt,
                source_pane,
                source_tab_count,
                cand.insert_at,
            ) else {
                continue;
            };
            return match target {
                super::dock_panes::TabDropTarget::IntoTabBar { pane_id, insert_at } => {
                    if pane_id == source_pane {
                        TabDragOutcome::ReorderSamePane {
                            pane_id,
                            from: self.source_index,
                            to: insert_at,
                        }
                    } else {
                        TabDragOutcome::MoveToPane {
                            source_pane,
                            source_index: self.source_index,
                            target_pane: pane_id,
                            insert_at: Some(insert_at),
                        }
                    }
                }
                super::dock_panes::TabDropTarget::IntoPane { pane_id } => {
                    TabDragOutcome::MoveToPane {
                        source_pane,
                        source_index: self.source_index,
                        target_pane: pane_id,
                        insert_at: None,
                    }
                }
                super::dock_panes::TabDropTarget::Split {
                    pane_id,
                    axis,
                    before,
                    ..
                } => TabDragOutcome::SplitEdge {
                    source_pane,
                    source_index: self.source_index,
                    target_pane: pane_id,
                    axis,
                    before,
                },
            };
        }
        if self.target_index != self.source_index {
            TabDragOutcome::ReorderSamePane {
                pane_id: source_pane,
                from: self.source_index,
                to: self.target_index,
            }
        } else {
            TabDragOutcome::Cancel
        }
    }
}

/// Drag state enforcing `4px` reorder threshold, `18px` vertical detach buffer, and `150ms` slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TabDragReorderState {
    pub(crate) source_index: usize,
    pub(crate) target_index: usize,
    pub(crate) origin_x: f32,
    pub(crate) origin_y: f32,
    pub(crate) pointer_x: f32,
    pub(crate) pointer_y: f32,
    pub(crate) active: bool,
    pub(crate) detach_to_split: bool,
    pub(crate) detach_to_window: bool,
    pub(crate) slide_started_ms: u64,
}

impl TabDragReorderState {
    /// Updates drag classification from the latest pointer coordinate and viewport height/width.
    pub(crate) fn update(
        &mut self,
        x: f32,
        y: f32,
        tabbar_top: f32,
        tabbar_bottom: f32,
        window_w: f32,
        window_h: f32,
    ) {
        self.pointer_x = x;
        self.pointer_y = y;
        let dx = (x - self.origin_x).abs();
        let dy = (y - self.origin_y).abs();
        if !self.active && dx >= TAB_DRAG_REORDER_THRESHOLD_PX {
            self.active = true;
        }
        // Require escaping the 32px rail by an 18px vertical buffer before triggering split detach.
        let outside_vertical_buffer = y < tabbar_top - TAB_DRAG_DETACH_VERTICAL_PX
            || y > tabbar_bottom + TAB_DRAG_DETACH_VERTICAL_PX;
        self.detach_to_split = self.active && outside_vertical_buffer && dy > 0.0;
        self.detach_to_window = self.active
            && (x < -TAB_DETACH_OUTSIDE_WINDOW_PX
                || y < -TAB_DETACH_OUTSIDE_WINDOW_PX
                || x > window_w + TAB_DETACH_OUTSIDE_WINDOW_PX
                || y > window_h + TAB_DETACH_OUTSIDE_WINDOW_PX);
    }

    /// Evaluates the ease-out-cubic slide progress (`0.0..=1.0`) over `TAB_REORDER_SLIDE_MS`.
    pub(crate) fn slide_progress(&self, now_ms: u64) -> f32 {
        let elapsed = now_ms.saturating_sub(self.slide_started_ms) as f32;
        let t = (elapsed / TAB_REORDER_SLIDE_MS as f32).clamp(0.0, 1.0);
        let inv = 1.0 - t;
        1.0 - inv * inv * inv
    }
}

/// Inline `Shift+F6` tab rename state pre-selecting only the stem before the extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabRenameState {
    pub(crate) view_raw: u64,
    pub(crate) draft: String,
    pub(crate) selection_end_byte: usize,
    pub(crate) error: Option<String>,
}

impl TabRenameState {
    /// Begins inline rename for `filename`, selecting the stem up to the last dot.
    pub(crate) fn begin(view_raw: u64, filename: &str) -> Self {
        let stem_end = match filename.rfind('.') {
            Some(pos) if pos > 0 => pos,
            _ => filename.len(),
        };
        Self {
            view_raw,
            draft: filename.to_string(),
            selection_end_byte: stem_end,
            error: None,
        }
    }
}

/// Horizontal tab-rail scroll state tracking `24px` edge fades and close-button width locking.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TabBarScrollState {
    pub(crate) scroll_x: f32,
    pub(crate) total_width: f32,
    pub(crate) viewport_width: f32,
    pub(crate) locked_tab_width_px: Option<f32>,
}

impl TabBarScrollState {
    /// Computes whether the left and right `24.0px` edge fades should be active.
    pub(crate) fn edge_fades(&self) -> (bool, bool) {
        let overflow = self.total_width > self.viewport_width + 0.5;
        if !overflow {
            return (false, false);
        }
        let max_scroll = (self.total_width - self.viewport_width).max(0.0);
        (self.scroll_x > 0.5, self.scroll_x < max_scroll - 0.5)
    }

    /// Locks tab width while the user hovers consecutive close buttons; clears on rail exit.
    pub(crate) fn lock_width_on_close(&mut self, current_width: f32) {
        if current_width.is_finite() && current_width >= TAB_MIN_WIDTH_PX {
            self.locked_tab_width_px = Some(current_width.min(TAB_MAX_WIDTH_PX));
        }
    }

    /// Releases the locked tab width once the pointer exits the tab rail.
    pub(crate) fn unlock_width_on_exit(&mut self) {
        self.locked_tab_width_px = None;
    }

    /// Clamps `target_range` into the visible scroll window leaving `24px` fade safety margin.
    pub(crate) fn scroll_to_reveal(&mut self, tab_start: f32, tab_end: f32) {
        let max_scroll = (self.total_width - self.viewport_width).max(0.0);
        if tab_start < self.scroll_x + TAB_EDGE_FADE_PX {
            self.scroll_x = (tab_start - TAB_EDGE_FADE_PX).clamp(0.0, max_scroll);
        } else if tab_end > self.scroll_x + self.viewport_width - TAB_EDGE_FADE_PX {
            self.scroll_x =
                (tab_end - self.viewport_width + TAB_EDGE_FADE_PX).clamp(0.0, max_scroll);
        }
    }
}

/// Applies minimal parent-directory disambiguation to duplicate tab titles (`a/mod.rs` vs `b/mod.rs`).
pub(crate) fn disambiguate_tab_titles(tabs: &mut [TabMeta]) {
    let base_names: Vec<String> = tabs
        .iter()
        .map(|tab| {
            tab.path
                .as_deref()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| tab.title.clone())
        })
        .collect();
    let paths: Vec<Option<String>> = tabs
        .iter()
        .map(|tab| {
            tab.path
                .as_ref()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        })
        .collect();

    for idx in 0..tabs.len() {
        let Some(ref my_path) = paths[idx] else {
            continue;
        };
        let peers: Vec<&str> = base_names
            .iter()
            .enumerate()
            .filter_map(|(other, name)| {
                if *name != base_names[idx] {
                    return None;
                }
                paths[other].as_deref().filter(|p| *p != my_path.as_str())
            })
            .collect();
        if peers.is_empty() {
            tabs[idx].title = base_names[idx].clone();
            continue;
        }
        tabs[idx].title = minimal_parent_suffix(my_path, &peers);
    }
}

/// Stably orders pinned tabs ahead of normal and preview tabs.
pub(crate) fn sort_pinned_first(tabs: &mut [TabMeta]) {
    tabs.sort_by_key(|tab| !tab.pinned);
}

fn minimal_parent_suffix(path: &str, others: &[&str]) -> String {
    let comps: Vec<&str> = path.split('/').collect();
    for depth in 1..=comps.len() {
        let candidate = comps[comps.len().saturating_sub(depth)..].join("/");
        let collides = others.iter().any(|other| {
            let o: Vec<&str> = other.split('/').collect();
            o[o.len().saturating_sub(depth)..].join("/") == candidate
        });
        if !collides {
            return candidate;
        }
    }
    path.to_string()
}

/// Computes a clamped tab width inside `[80.0, 180.0]` logical pixels.
pub(crate) fn clamped_tab_width(estimated_px: f32) -> f32 {
    if !estimated_px.is_finite() {
        return TAB_MIN_WIDTH_PX;
    }
    estimated_px.clamp(TAB_MIN_WIDTH_PX, TAB_MAX_WIDTH_PX)
}
