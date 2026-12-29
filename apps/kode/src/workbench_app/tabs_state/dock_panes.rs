// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "Recursive kpui_dock split tree coordinator wired into WP-C3 editor emission and tests"
)]

//! Recursive multi-pane split manager backed directly by `kpui::dock::{DockArea, DockTree}`.

mod collapse;
pub(crate) mod drop_zone;

pub(crate) use self::drop_zone::{TabDropTarget, resolve_pane_drop_target};

use std::collections::BTreeMap;

use kode_core::services::ViewId;
use kpui::dock::{
    DockArea, DockError, DockNode, DockNodeId, DockTab, DockTree, DropZone, PaneRect, PanelId,
    SplitAxis,
};
use kpui::kernel::Kernel;
use kpui::types::{LocalNodeKey, NodeId, Px, Rect, ScaleFactor, ScopeId};

use self::collapse::{
    ProjectedPane, build_collapsed_plan, materialize_plan, plan_has_pruned_empty,
    tree_from_projection,
};
use super::{ClosedTabStack, MruOrder, NavigationHistory, TabMeta};
use crate::workbench_app::controller::SecondaryPaneView;
use crate::workbench_app::model::TabView;

/// Persistent editor split topology, per-pane MRU lists, closed stack, and navigation history.
#[derive(Clone, Debug)]
pub(crate) struct RecursiveSplitState {
    dock: DockArea,
    active_pane: DockNodeId,
    view_to_scope: BTreeMap<ViewId, ScopeId>,
    scope_to_view: BTreeMap<u64, ViewId>,
    pane_mru: BTreeMap<DockNodeId, MruOrder>,
    pane_active_view: BTreeMap<DockNodeId, ViewId>,
    tab_meta: BTreeMap<ViewId, TabMeta>,
    next_scope_raw: u64,
    next_panel_raw: u64,
    pub(crate) closed_tabs: ClosedTabStack,
    pub(crate) nav_history: NavigationHistory,
}

impl Default for RecursiveSplitState {
    fn default() -> Self {
        Self::new(Rect::from_xywh(0.0, 0.0, 1000.0, 700.0))
    }
}

impl RecursiveSplitState {
    /// Creates an empty single-pane recursive dock tree over `bounds`.
    pub(crate) fn new(bounds: Rect<Px>) -> Self {
        let scale = ScaleFactor::default();
        let tree = DockTree::new();
        let root = tree.root();
        Self {
            dock: DockArea::new(tree, bounds, scale),
            active_pane: root,
            view_to_scope: BTreeMap::new(),
            scope_to_view: BTreeMap::new(),
            pane_mru: BTreeMap::new(),
            pane_active_view: BTreeMap::new(),
            tab_meta: BTreeMap::new(),
            next_scope_raw: 1,
            next_panel_raw: 1,
            closed_tabs: ClosedTabStack::new(),
            nav_history: NavigationHistory::new(),
        }
    }

    /// Returns a shared reference to the underlying `kpui_dock::DockArea`.
    pub(crate) const fn dock_area(&self) -> &DockArea {
        &self.dock
    }

    /// Returns a shared reference to the underlying `kpui_dock::DockTree`.
    pub(crate) const fn tree(&self) -> &DockTree {
        self.dock.tree()
    }

    /// Returns the currently focused dock leaf pane.
    pub(crate) const fn active_pane(&self) -> DockNodeId {
        self.active_pane
    }

    /// Moves focus to `pane` when it addresses a live leaf node.
    pub(crate) fn focus_pane(&mut self, pane: DockNodeId) -> bool {
        match self.dock.tree().node(pane) {
            Some(DockNode::Tabs { .. } | DockNode::Empty) => {
                self.active_pane = pane;
                true
            }
            _ => false,
        }
    }

    /// Allocates or retrieves the stable runtime `ScopeId` assigned to `view_id`.
    pub(crate) fn scope_for_view(&mut self, view_id: ViewId) -> ScopeId {
        if let Some(&existing) = self.view_to_scope.get(&view_id) {
            return existing;
        }
        let scope = ScopeId::from_raw(self.next_scope_raw);
        self.next_scope_raw = self.next_scope_raw.saturating_add(1);
        self.view_to_scope.insert(view_id, scope);
        self.scope_to_view.insert(scope.raw(), view_id);
        scope
    }

    /// Resolves a `ScopeId` back to its owning `ViewId`.
    pub(crate) fn view_for_scope(&self, scope: ScopeId) -> Option<ViewId> {
        self.scope_to_view.get(&scope.raw()).copied()
    }

    /// Registers a `ScopeId <-> ViewId` binding created externally (e.g. a mounted kernel scope).
    pub(crate) fn bind_external_scope(&mut self, view_id: ViewId, scope: ScopeId) {
        self.view_to_scope.insert(view_id, scope);
        self.scope_to_view.insert(scope.raw(), view_id);
    }

    /// Creates a `DockTab` carrying a persistent `PanelId` and mounted `ScopeId`.
    pub(crate) fn make_dock_tab(&mut self, view_id: ViewId, title_id: u32) -> DockTab {
        let scope = self.scope_for_view(view_id);
        let panel_id = PanelId::new(self.next_panel_raw);
        self.next_panel_raw = self.next_panel_raw.saturating_add(1);
        let tab = DockTab::new(scope, title_id);
        match panel_id {
            Some(pid) => tab.with_panel_id(pid),
            None => tab,
        }
    }

    /// Inserts `view_id` into `pane` and records it in that pane's MRU order.
    pub(crate) fn open_view_in_pane(
        &mut self,
        pane: DockNodeId,
        view_id: ViewId,
        meta: TabMeta,
    ) -> Result<(), DockError> {
        let scope = meta.scope_id;
        self.view_to_scope.insert(view_id, scope);
        self.scope_to_view.insert(scope.raw(), view_id);
        self.tab_meta.insert(view_id, meta);
        let tab = self.make_dock_tab(view_id, view_id.raw() as u32);
        self.dock.tree_mut().add_tab(pane, tab)?;
        let active_idx = self
            .dock
            .tree()
            .pane_tabs(pane)
            .map_or(0, |t| t.len().saturating_sub(1));
        self.dock.tree_mut().set_active_tab(pane, active_idx)?;
        self.pane_mru.entry(pane).or_default().commit_active(scope);
        self.pane_active_view.insert(pane, view_id);
        self.active_pane = pane;
        Ok(())
    }

    /// Splits `target_pane` recursively along `axis`, creating an arbitrary 3+ pane tree.
    pub(crate) fn split_pane(
        &mut self,
        target_pane: DockNodeId,
        axis: SplitAxis,
        ratio: f32,
        new_view: ViewId,
        place_first: bool,
    ) -> Result<(DockNodeId, DockNodeId), DockError> {
        let new_tab = self.make_dock_tab(new_view, new_view.raw() as u32);
        let existing_mru = self.pane_mru.remove(&target_pane).unwrap_or_default();
        let existing_active = self.pane_active_view.remove(&target_pane);
        let (first, second) =
            self.dock
                .tree_mut()
                .split_node(target_pane, axis, ratio, new_tab, place_first)?;
        let (new_pane, old_pane) = if place_first {
            (first, second)
        } else {
            (second, first)
        };
        self.pane_mru.insert(old_pane, existing_mru);
        if let Some(prev_active) = existing_active {
            self.pane_active_view.insert(old_pane, prev_active);
        }
        let mut nm = MruOrder::new();
        nm.commit_active(new_tab.panel_scope());
        self.pane_mru.insert(new_pane, nm);
        self.pane_active_view.insert(new_pane, new_view);
        self.active_pane = new_pane;
        Ok((first, second))
    }

    /// Moves a tab between panes using `kpui_dock::DockArea` zero-unmount `ScopeId` transfer.
    #[allow(
        clippy::too_many_arguments,
        reason = "Forwards exact kernel transfer target alongside source/target dock panes"
    )]
    pub(crate) fn move_tab_zero_unmount(
        &mut self,
        kernel: &mut Kernel,
        source_pane: DockNodeId,
        tab_index: usize,
        target_pane: DockNodeId,
        zone: DropZone,
        target_parent_node: NodeId,
        local_key: LocalNodeKey,
    ) -> Result<(), DockError> {
        let bounds = self.dock.bounds();
        let scale = ScaleFactor::default();
        let panes = self.dock.tree().compute_layout(bounds, scale)?;
        let target_rect = panes
            .iter()
            .find(|p| p.node() == target_pane)
            .map(PaneRect::logical)
            .ok_or(DockError::InvalidNode(target_pane))?;
        let drop_pt = zone_sample_point(target_rect, zone);
        let source_origin = panes
            .iter()
            .find(|p| p.node() == source_pane)
            .map(|p| {
                kpui::types::Point::new(
                    Px(p.logical().origin.x.0 + 4.0),
                    Px(p.logical().origin.y.0 + 4.0),
                )
            })
            .unwrap_or(drop_pt);
        let moved_scope = self
            .dock
            .tree()
            .pane_tabs(source_pane)
            .and_then(|t| t.get(tab_index))
            .map(DockTab::panel_scope)
            .ok_or(DockError::InvalidTabIndex {
                index: tab_index,
                len: self
                    .dock
                    .tree()
                    .pane_tabs(source_pane)
                    .map_or(0, <[DockTab]>::len),
            })?;
        self.dock
            .begin_tab_drag(source_pane, tab_index, source_origin)?;
        let _ = self.dock.update_tab_drag(drop_pt);
        let _ = self
            .dock
            .commit_tab_drag(kernel, target_parent_node, local_key)?;
        if let Some(mru) = self.pane_mru.get_mut(&source_pane) {
            mru.remove(moved_scope);
        }
        self.collapse_empty_leaves();
        if let Some(dest) = self.find_pane_for_scope(moved_scope) {
            self.pane_mru
                .entry(dest)
                .or_default()
                .commit_active(moved_scope);
            if let Some(view) = self.view_for_scope(moved_scope) {
                self.pane_active_view.insert(dest, view);
            }
            self.active_pane = dest;
        }
        Ok(())
    }

    /// Closes a tab and collapses empty parent `Split` nodes so siblings expand to `100%`.
    pub(crate) fn close_tab_and_collapse(
        &mut self,
        pane: DockNodeId,
        tab_index: usize,
    ) -> Result<DockTab, DockError> {
        let removed = self.dock.tree_mut().remove_tab(pane, tab_index)?;
        if let Some(mru) = self.pane_mru.get_mut(&pane) {
            mru.remove(removed.panel_scope());
        }
        self.collapse_empty_leaves();
        Ok(removed)
    }

    /// Returns all live leaf pane IDs in left-to-right / top-to-bottom DFS order.
    pub(crate) fn leaf_panes(&self) -> Vec<DockNodeId> {
        let mut out = Vec::new();
        collect_leaves(self.dock.tree(), self.dock.tree().root(), &mut out);
        out
    }

    /// Returns the number of live leaf panes (`1` when unsplit, `3+` when nested).
    pub(crate) fn pane_count(&self) -> usize {
        self.leaf_panes().len()
    }

    /// Computes checked pane layout rectangles via `kpui_dock::DockTree::compute_layout`.
    pub(crate) fn compute_pane_rects(
        &self,
        bounds: Rect<Px>,
        scale: ScaleFactor,
    ) -> Result<Vec<PaneRect>, DockError> {
        self.dock.tree().compute_layout(bounds, scale)
    }

    /// Finds the leaf pane currently hosting `scope`.
    pub(crate) fn find_pane_for_scope(&self, scope: ScopeId) -> Option<DockNodeId> {
        self.leaf_panes().into_iter().find(|&id| {
            self.dock
                .tree()
                .pane_tabs(id)
                .is_some_and(|tabs| tabs.iter().any(|t| t.panel_scope() == scope))
        })
    }

    /// Returns mutable access to `pane`'s MRU order.
    pub(crate) fn pane_mru_mut(&mut self, pane: DockNodeId) -> &mut MruOrder {
        self.pane_mru.entry(pane).or_default()
    }

    /// Returns shared access to `pane`'s MRU order.
    pub(crate) fn pane_mru(&self, pane: DockNodeId) -> Option<&MruOrder> {
        self.pane_mru.get(&pane)
    }

    /// Returns metadata for `view_id`, if registered.
    pub(crate) fn meta(&self, view_id: ViewId) -> Option<&TabMeta> {
        self.tab_meta.get(&view_id)
    }

    /// Returns mutable metadata for `view_id`, if registered.
    pub(crate) fn meta_mut(&mut self, view_id: ViewId) -> Option<&mut TabMeta> {
        self.tab_meta.get_mut(&view_id)
    }

    /// Removes empty leaf panes by promoting their sibling into the parent `Split` slot.
    pub(crate) fn collapse_empty_leaves(&mut self) {
        let old_tree = self.dock.tree().clone();
        let Some(plan) = build_collapsed_plan(&old_tree, old_tree.root()) else {
            let next_tree = DockTree::new();
            let root = next_tree.root();
            self.dock = DockArea::new(next_tree, self.dock.bounds(), ScaleFactor::default());
            self.pane_mru.clear();
            self.pane_active_view.clear();
            self.active_pane = root;
            return;
        };
        if !plan_has_pruned_empty(&old_tree, old_tree.root()) {
            return;
        }
        let mut next_tree = DockTree::new();
        let next_root = next_tree.root();
        let mut id_map = BTreeMap::new();
        materialize_plan(&mut next_tree, next_root, &plan, &mut id_map);
        let mut next_mru = BTreeMap::new();
        let mut next_active = BTreeMap::new();
        for (old_id, new_id) in &id_map {
            if let Some(mru) = self.pane_mru.remove(old_id) {
                next_mru.insert(*new_id, mru);
            }
            if let Some(view) = self.pane_active_view.remove(old_id) {
                next_active.insert(*new_id, view);
            }
        }
        self.pane_mru = next_mru;
        self.pane_active_view = next_active;
        let next_focus = id_map
            .get(&self.active_pane)
            .copied()
            .or_else(|| id_map.values().next().copied())
            .unwrap_or_else(|| next_tree.root());
        self.dock = DockArea::new(next_tree, self.dock.bounds(), ScaleFactor::default());
        self.active_pane = next_focus;
    }

    /// Builds a transient `DockTree` mirroring live tabs and an optional legacy secondary split.
    pub(crate) fn from_projection(
        all_tabs: &[TabView],
        secondary: Option<&SecondaryPaneView>,
    ) -> (DockTree, Vec<ProjectedPane>) {
        tree_from_projection(all_tabs, secondary)
    }
}

fn collect_leaves(tree: &DockTree, id: DockNodeId, out: &mut Vec<DockNodeId>) {
    match tree.node(id) {
        Some(DockNode::Empty | DockNode::Tabs { .. }) => out.push(id),
        Some(DockNode::Split { first, second, .. }) => {
            collect_leaves(tree, *first, out);
            collect_leaves(tree, *second, out);
        }
        None => {}
    }
}

fn zone_sample_point(rect: Rect<Px>, zone: DropZone) -> kpui::types::Point<Px> {
    let x = rect.origin.x.0;
    let y = rect.origin.y.0;
    let w = rect.size.width.0;
    let h = rect.size.height.0;
    match zone {
        DropZone::Left => kpui::types::Point::new(Px(x + w * 0.1), Px(y + h * 0.5)),
        DropZone::Right => kpui::types::Point::new(Px(x + w * 0.9), Px(y + h * 0.5)),
        DropZone::Top => kpui::types::Point::new(Px(x + w * 0.5), Px(y + h * 0.1)),
        DropZone::Bottom => kpui::types::Point::new(Px(x + w * 0.5), Px(y + h * 0.9)),
        _ => kpui::types::Point::new(Px(x + w * 0.5), Px(y + h * 0.5)),
    }
}
