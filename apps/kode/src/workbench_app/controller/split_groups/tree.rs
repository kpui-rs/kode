// @author kongweiguang
#![deny(unsafe_code)]

//! Complete multi-pane split state supporting arbitrary Horizontal/Vertical nesting.

use std::collections::BTreeMap;

use kode_core::services::ViewId;

use super::DEFAULT_SPLIT_RATIO;
use super::tree_node::{
    PaneId, PaneTabsState, SplitAxisKind, SplitId, SplitTreeNode, clamp_ratio_for_min_pane,
};
use super::tree_session::{SessionSplitSnapshot, decode_snapshot, encode_snapshot};

/// Complete multi-pane split state supporting arbitrary Horizontal/Vertical nesting.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SplitTreeState {
    root: SplitTreeNode,
    panes: BTreeMap<PaneId, PaneTabsState>,
    focused: PaneId,
    next_pane_id: u32,
    next_split_id: u32,
}

impl Default for SplitTreeState {
    fn default() -> Self {
        Self::new()
    }
}

impl SplitTreeState {
    /// Creates a single-pane unsplit tree rooted at `PaneId(0)`.
    #[must_use]
    pub(crate) fn new() -> Self {
        let root_id = PaneId(0);
        let mut panes = BTreeMap::new();
        panes.insert(root_id, PaneTabsState::new(root_id));
        Self {
            root: SplitTreeNode::Pane(root_id),
            panes,
            focused: root_id,
            next_pane_id: 1,
            next_split_id: 0,
        }
    }

    pub(super) fn from_parts(
        root: SplitTreeNode,
        panes: BTreeMap<PaneId, PaneTabsState>,
        focused: PaneId,
        next_pane_id: u32,
        next_split_id: u32,
    ) -> Self {
        Self {
            root,
            panes,
            focused,
            next_pane_id,
            next_split_id,
        }
    }

    /// Returns the root tree node.
    #[must_use]
    pub(crate) const fn root(&self) -> &SplitTreeNode {
        &self.root
    }

    /// Returns the currently focused pane ID.
    #[must_use]
    pub(crate) const fn focused(&self) -> PaneId {
        self.focused
    }

    /// Returns whether more than one pane exists.
    #[must_use]
    pub(crate) fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    /// Returns the number of live leaf panes.
    #[must_use]
    pub(crate) fn pane_count(&self) -> usize {
        self.panes.len()
    }

    /// Returns leaf panes in DFS display order.
    #[must_use]
    pub(crate) fn pane_order(&self) -> Vec<PaneId> {
        self.root.panes()
    }

    /// Returns immutable state for `pane`.
    #[must_use]
    pub(crate) fn pane(&self, pane: PaneId) -> Option<&PaneTabsState> {
        self.panes.get(&pane)
    }

    /// Returns mutable state for `pane`.
    pub(crate) fn pane_mut(&mut self, pane: PaneId) -> Option<&mut PaneTabsState> {
        self.panes.get_mut(&pane)
    }

    /// Focuses `pane` when it exists in the tree.
    pub(crate) fn focus_pane(&mut self, pane: PaneId) -> bool {
        if !self.panes.contains_key(&pane) {
            return false;
        }
        self.focused = pane;
        true
    }

    /// Cycles focus forward (`next = true`) or backward (`next = false`) in DFS order.
    pub(crate) fn cycle_focus(&mut self, next: bool) -> PaneId {
        let order = self.pane_order();
        if order.len() < 2 {
            return self.focused;
        }
        let pos = order.iter().position(|&p| p == self.focused).unwrap_or(0);
        let idx = if next {
            (pos + 1) % order.len()
        } else {
            (pos + order.len() - 1) % order.len()
        };
        self.focused = order[idx];
        self.focused
    }

    /// Splits `target` along `axis` and focuses the newly created pane.
    pub(crate) fn split_pane(
        &mut self,
        target: PaneId,
        axis: SplitAxisKind,
        before: bool,
        initial_view: Option<ViewId>,
    ) -> Option<PaneId> {
        if !self.panes.contains_key(&target) {
            return None;
        }
        let new_id = PaneId(self.next_pane_id);
        let split_id = SplitId(self.next_split_id);
        if !self.root.split_leaf(target, split_id, axis, new_id, before) {
            return None;
        }
        self.next_pane_id = self.next_pane_id.saturating_add(1);
        self.next_split_id = self.next_split_id.saturating_add(1);
        let mut new_pane = PaneTabsState::new(new_id);
        if let Some(vid) = initial_view {
            new_pane.insert_and_focus(vid, None);
        }
        self.panes.insert(new_id, new_pane);
        self.focused = new_id;
        Some(new_id)
    }

    /// Closes `pane`, collapsing its parent split and returning any orphaned tabs.
    pub(crate) fn close_pane(&mut self, pane: PaneId) -> Vec<ViewId> {
        if self.panes.len() <= 1 || !self.panes.contains_key(&pane) {
            return Vec::new();
        }
        let order = self.pane_order();
        let pos = order.iter().position(|&p| p == pane).unwrap_or(0);
        let fallback = order
            .get(pos + 1)
            .or_else(|| pos.checked_sub(1).and_then(|i| order.get(i)))
            .copied();
        if !self.root.remove_leaf(pane) {
            return Vec::new();
        }
        let orphaned = self
            .panes
            .remove(&pane)
            .map_or_else(Vec::new, |p| p.tab_order);
        if self.focused == pane
            && let Some(next_focus) = fallback
        {
            self.focused = next_focus;
        }
        orphaned
    }

    /// Moves `view_id` from `source` to `target` (optionally at `insert_at`), collapsing `source`
    /// if it becomes empty.
    pub(crate) fn move_tab(
        &mut self,
        view_id: ViewId,
        source: PaneId,
        target: PaneId,
        insert_at: Option<usize>,
    ) -> bool {
        if source == target {
            if let (Some(src), Some(at)) = (self.panes.get_mut(&source), insert_at)
                && let Some(from) = src.tab_order.iter().position(|&v| v == view_id)
            {
                let to = at.min(src.tab_order.len().saturating_sub(1));
                return src.reorder(from, to);
            }
            return false;
        }
        if !self.panes.contains_key(&target) {
            return false;
        }
        let removed = self
            .panes
            .get_mut(&source)
            .is_some_and(|p| p.remove_view(view_id));
        if !removed {
            return false;
        }
        if let Some(dst) = self.panes.get_mut(&target) {
            dst.insert_and_focus(view_id, insert_at);
        }
        let empty = self.panes.get(&source).is_some_and(PaneTabsState::is_empty);
        if empty && self.panes.len() > 1 {
            let _ = self.close_pane(source);
        }
        self.focused = target;
        true
    }

    /// Moves the focused pane's active tab to the next pane in DFS order.
    pub(crate) fn move_active_tab_to_other_pane(&mut self) -> Option<PaneId> {
        if self.panes.len() < 2 {
            return None;
        }
        let source = self.focused;
        let active = self.panes.get(&source)?.active_view?;
        let order = self.pane_order();
        let pos = order.iter().position(|&p| p == source)?;
        let target = order[(pos + 1) % order.len()];
        self.move_tab(active, source, target, None)
            .then_some(target)
    }

    /// Updates a divider ratio clamped to `min_pane_px` inside `span_px`.
    pub(crate) fn set_ratio_clamped(
        &mut self,
        split_id: SplitId,
        desired_ratio: f32,
        span_px: f32,
        min_pane_px: f32,
    ) -> Option<f32> {
        let clamped = clamp_ratio_for_min_pane(desired_ratio, span_px, min_pane_px);
        let slot = self.root.ratio_mut(split_id)?;
        *slot = clamped;
        Some(clamped)
    }

    /// Resets a divider ratio back to `0.5` (double-click behavior).
    pub(crate) fn reset_ratio(&mut self, split_id: SplitId) -> bool {
        let Some(slot) = self.root.ratio_mut(split_id) else {
            return false;
        };
        *slot = DEFAULT_SPLIT_RATIO;
        true
    }

    /// Flattens every pane's tabs into the focused pane, removing all splits.
    pub(crate) fn unsplit_all(&mut self) {
        let order = self.pane_order();
        let keep = self.focused;
        let mut merged = Vec::new();
        let mut active = None;
        let mut scroll = (0_u64, 0_usize);
        for id in order {
            if let Some(p) = self.panes.remove(&id) {
                if id == keep {
                    active = p.active_view;
                    scroll = (p.scroll_line, p.scroll_col);
                }
                for vid in p.tab_order {
                    if !merged.contains(&vid) {
                        merged.push(vid);
                    }
                }
            }
        }
        let mut single = PaneTabsState::new(keep);
        single.tab_order = merged;
        single.active_view = active.or_else(|| single.tab_order.last().copied());
        single.scroll_line = scroll.0;
        single.scroll_col = scroll.1;
        self.root = SplitTreeNode::Pane(keep);
        self.panes.insert(keep, single);
    }

    /// Serializes the full split tree, pane tab lists, scroll offsets, and focused pane.
    #[must_use]
    pub(crate) fn to_session_snapshot(
        &self,
        slot_of: impl Fn(ViewId) -> Option<usize>,
    ) -> SessionSplitSnapshot {
        encode_snapshot(self, slot_of)
    }

    /// Restores a split tree from a serialized snapshot, skipping missing views cleanly.
    #[must_use]
    pub(crate) fn from_session_snapshot(
        snap: &SessionSplitSnapshot,
        view_of: impl Fn(usize) -> Option<ViewId>,
    ) -> Self {
        decode_snapshot(snap, view_of)
    }
}
