// @author kongweiguang
#![deny(unsafe_code)]

//! Recursive binary tree node and per-pane tab state modeled on `ref/winc` `panes.rs`.

#[cfg(test)]
use kode_core::services::ViewId;

#[cfg(test)]
use super::{DEFAULT_SPLIT_RATIO, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO};

/// Minimum logical width or height (px) enforced on each side of an editor split divider.
pub(crate) const MIN_EDITOR_PANE_PX: f32 = 160.0;

/// Stable unique identity of one leaf pane within an editor split tree.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PaneId(pub(crate) u32);

#[cfg(test)]
impl PaneId {
    /// Raw integer identifier for node keys and route payloads.
    #[must_use]
    pub(crate) const fn raw(self) -> u32 {
        self.0
    }
}

/// Stable unique identity of one internal split divider within an editor split tree.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SplitId(pub(crate) u32);

#[cfg(test)]
impl SplitId {
    /// Raw integer identifier for divider node keys and splitter drag IDs.
    #[must_use]
    pub(crate) const fn raw(self) -> u32 {
        self.0
    }
}

/// Split orientation of an internal node in the pane tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum SplitAxisKind {
    /// Side-by-side left and right panes (`Split Right`).
    #[default]
    Horizontal,
    /// Stacked top and bottom panes (`Split Down`).
    Vertical,
}

impl SplitAxisKind {
    /// Maps this orientation to `kpui::dock::SplitAxis`.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn to_dock_axis(self) -> kpui::dock::SplitAxis {
        match self {
            Self::Horizontal => kpui::dock::SplitAxis::Horizontal,
            Self::Vertical => kpui::dock::SplitAxis::Vertical,
        }
    }

    /// Maps a `kpui::dock::SplitAxis` back to `SplitAxisKind`.
    #[must_use]
    pub(crate) const fn from_dock_axis(axis: kpui::dock::SplitAxis) -> Self {
        match axis {
            kpui::dock::SplitAxis::Horizontal => Self::Horizontal,
            kpui::dock::SplitAxis::Vertical => Self::Vertical,
            _ => Self::Horizontal,
        }
    }
}

/// Per-pane tab order, active view, and independent scroll coordinates.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PaneTabsState {
    pub(crate) id: PaneId,
    pub(crate) tab_order: Vec<ViewId>,
    pub(crate) active_view: Option<ViewId>,
    pub(crate) scroll_line: u64,
    pub(crate) scroll_col: usize,
}

#[cfg(test)]
impl PaneTabsState {
    /// Creates an empty pane state.
    #[must_use]
    pub(crate) const fn new(id: PaneId) -> Self {
        Self {
            id,
            tab_order: Vec::new(),
            active_view: None,
            scroll_line: 0,
            scroll_col: 0,
        }
    }

    /// Returns whether this pane currently holds no tabs.
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.tab_order.is_empty()
    }

    /// Inserts `view_id` if absent (optionally at `insert_at`) and focuses it.
    pub(crate) fn insert_and_focus(&mut self, view_id: ViewId, insert_at: Option<usize>) {
        if let Some(existing) = self.tab_order.iter().position(|&v| v == view_id) {
            if let Some(target) = insert_at {
                let bounded = target.min(self.tab_order.len().saturating_sub(1));
                if existing != bounded {
                    let v = self.tab_order.remove(existing);
                    self.tab_order.insert(bounded, v);
                }
            }
        } else {
            let at = insert_at.map_or(self.tab_order.len(), |i| i.min(self.tab_order.len()));
            self.tab_order.insert(at, view_id);
        }
        self.active_view = Some(view_id);
    }

    /// Removes `view_id` and selects a deterministic neighbor if it was active.
    pub(crate) fn remove_view(&mut self, view_id: ViewId) -> bool {
        let Some(idx) = self.tab_order.iter().position(|&v| v == view_id) else {
            return false;
        };
        self.tab_order.remove(idx);
        if self.active_view == Some(view_id) {
            self.active_view = self
                .tab_order
                .get(idx)
                .or_else(|| self.tab_order.last())
                .copied();
        }
        true
    }

    /// Moves a tab from `from_index` to `to_index` inside this pane.
    pub(crate) fn reorder(&mut self, from_index: usize, to_index: usize) -> bool {
        if from_index >= self.tab_order.len() || to_index >= self.tab_order.len() {
            return false;
        }
        if from_index == to_index {
            return false;
        }
        let moved = self.tab_order.remove(from_index);
        self.tab_order.insert(to_index, moved);
        true
    }
}

/// Recursive binary tree representing arbitrary nested horizontal and vertical splits.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SplitTreeNode {
    Pane(PaneId),
    Split {
        id: SplitId,
        axis: SplitAxisKind,
        ratio: f32,
        first: Box<Self>,
        second: Box<Self>,
    },
}

#[cfg(test)]
impl SplitTreeNode {
    /// Collects leaf panes in left-to-right, top-to-bottom DFS order.
    pub(crate) fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect_panes(&mut out);
        out
    }

    fn collect_panes(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Pane(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.collect_panes(out);
                second.collect_panes(out);
            }
        }
    }

    /// Collects divider descriptors `(split_id, axis, ratio)` in pre-order traversal.
    pub(crate) fn dividers(&self) -> Vec<(SplitId, SplitAxisKind, f32)> {
        let mut out = Vec::new();
        self.collect_dividers(&mut out);
        out
    }

    fn collect_dividers(&self, out: &mut Vec<(SplitId, SplitAxisKind, f32)>) {
        if let Self::Split {
            id,
            axis,
            ratio,
            first,
            second,
        } = self
        {
            out.push((*id, *axis, *ratio));
            first.collect_dividers(out);
            second.collect_dividers(out);
        }
    }

    /// Splits leaf `target` into `first`/`second`, placing `new_pane` first when `before` is true.
    pub(crate) fn split_leaf(
        &mut self,
        target: PaneId,
        split_id: SplitId,
        axis: SplitAxisKind,
        new_pane: PaneId,
        before: bool,
    ) -> bool {
        match self {
            Self::Pane(id) if *id == target => {
                let (a, b) = if before {
                    (new_pane, target)
                } else {
                    (target, new_pane)
                };
                *self = Self::Split {
                    id: split_id,
                    axis,
                    ratio: DEFAULT_SPLIT_RATIO,
                    first: Box::new(Self::Pane(a)),
                    second: Box::new(Self::Pane(b)),
                };
                true
            }
            Self::Pane(_) => false,
            Self::Split { first, second, .. } => {
                first.split_leaf(target, split_id, axis, new_pane, before)
                    || second.split_leaf(target, split_id, axis, new_pane, before)
            }
        }
    }

    /// Removes leaf `pane` by promoting its sibling; returns `false` for a single-pane root.
    pub(crate) fn remove_leaf(&mut self, pane: PaneId) -> bool {
        let Self::Split { first, second, .. } = self else {
            return false;
        };
        if **first == Self::Pane(pane) {
            *self = std::mem::replace(second, Self::Pane(pane));
            return true;
        }
        if **second == Self::Pane(pane) {
            *self = std::mem::replace(first, Self::Pane(pane));
            return true;
        }
        first.remove_leaf(pane) || second.remove_leaf(pane)
    }

    /// Returns a mutable reference to the ratio for `split_id`, if present.
    pub(crate) fn ratio_mut(&mut self, split_id: SplitId) -> Option<&mut f32> {
        match self {
            Self::Pane(_) => None,
            Self::Split {
                id,
                ratio,
                first,
                second,
                ..
            } => {
                if *id == split_id {
                    return Some(ratio);
                }
                first
                    .ratio_mut(split_id)
                    .or_else(|| second.ratio_mut(split_id))
            }
        }
    }

    /// Returns the `(axis, ratio)` for `split_id`, if present.
    #[must_use]
    pub(crate) fn divider_info(&self, split_id: SplitId) -> Option<(SplitAxisKind, f32)> {
        match self {
            Self::Pane(_) => None,
            Self::Split {
                id,
                axis,
                ratio,
                first,
                second,
            } => {
                if *id == split_id {
                    return Some((*axis, *ratio));
                }
                first
                    .divider_info(split_id)
                    .or_else(|| second.divider_info(split_id))
            }
        }
    }
}

/// Clamps `desired_ratio` so both panes stay at least `min_pane_px` inside `span_px`.
#[cfg(test)]
#[must_use]
pub(crate) fn clamp_ratio_for_min_pane(desired_ratio: f32, span_px: f32, min_pane_px: f32) -> f32 {
    if !desired_ratio.is_finite() {
        return DEFAULT_SPLIT_RATIO;
    }
    let min_px = min_pane_px.max(0.0);
    if !span_px.is_finite() || span_px <= min_px * 2.0 {
        return desired_ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
    }
    let min_ratio = (min_px / span_px).clamp(0.05, 0.5);
    let max_ratio = (1.0 - min_ratio).max(min_ratio);
    desired_ratio.clamp(min_ratio, max_ratio)
}
