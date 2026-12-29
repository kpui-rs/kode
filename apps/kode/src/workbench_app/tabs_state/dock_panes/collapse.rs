// @author kongweiguang
#![deny(unsafe_code)]

//! Empty-leaf collapse and projection builders for `RecursiveSplitState`.

use std::collections::BTreeMap;

use kpui::dock::{DockNode, DockNodeId, DockTab, DockTree, SplitAxis};
use kpui::types::ScopeId;

use crate::workbench_app::controller::SecondaryPaneView;
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::model::TabView;

/// Normalized non-empty subtree snapshot used to rebuild a `DockTree` after pane collapse.
pub(super) enum CollapsedPlan {
    Leaf {
        old_id: DockNodeId,
        tabs: Vec<DockTab>,
        active: usize,
    },
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<Self>,
        second: Box<Self>,
    },
}

/// Returns whether any descendant leaf of `id` inside a `Split` is currently empty.
pub(super) fn plan_has_pruned_empty(tree: &DockTree, id: DockNodeId) -> bool {
    match tree.node(id) {
        Some(DockNode::Split { first, second, .. }) => {
            is_empty_leaf(tree, *first)
                || is_empty_leaf(tree, *second)
                || plan_has_pruned_empty(tree, *first)
                || plan_has_pruned_empty(tree, *second)
        }
        _ => false,
    }
}

/// Builds a pruned subtree plan promoting surviving siblings whenever a leaf empties.
pub(super) fn build_collapsed_plan(tree: &DockTree, id: DockNodeId) -> Option<CollapsedPlan> {
    match tree.node(id)? {
        DockNode::Empty => None,
        DockNode::Tabs { tabs, active } => {
            if tabs.is_empty() {
                None
            } else {
                Some(CollapsedPlan::Leaf {
                    old_id: id,
                    tabs: tabs.clone(),
                    active: (*active).min(tabs.len().saturating_sub(1)),
                })
            }
        }
        DockNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let left = build_collapsed_plan(tree, *first);
            let right = build_collapsed_plan(tree, *second);
            match (left, right) {
                (Some(l), Some(r)) => Some(CollapsedPlan::Split {
                    axis: *axis,
                    ratio: *ratio,
                    first: Box::new(l),
                    second: Box::new(r),
                }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            }
        }
    }
}

/// Materializes `plan` into `tree` starting at `target`, populating `old_id -> new_id`.
pub(super) fn materialize_plan(
    tree: &mut DockTree,
    target: DockNodeId,
    plan: &CollapsedPlan,
    id_map: &mut BTreeMap<DockNodeId, DockNodeId>,
) {
    match plan {
        CollapsedPlan::Leaf {
            old_id,
            tabs,
            active,
        } => {
            for &tab in tabs {
                let _ = tree.add_tab(target, tab);
            }
            let _ = tree.set_active_tab(target, *active);
            id_map.insert(*old_id, target);
        }
        CollapsedPlan::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let seed = first_seed_tab(second);
            let Ok((first_id, second_id)) = tree.split_node(target, *axis, *ratio, seed, false)
            else {
                return;
            };
            let _ = tree.remove_tab(second_id, 0);
            materialize_plan(tree, first_id, first, id_map);
            materialize_plan(tree, second_id, second, id_map);
        }
    }
}

/// Projected leaf pane `(dock_node_id, group_id, tabs, focused)`.
pub(super) type ProjectedPane = (DockNodeId, EditorGroupId, Vec<TabView>, bool);

/// Builds a transient `DockTree` mirroring live tabs and an optional legacy secondary split.
pub(super) fn tree_from_projection(
    all_tabs: &[TabView],
    secondary: Option<&SecondaryPaneView>,
) -> (DockTree, Vec<ProjectedPane>) {
    let mut tree = DockTree::new();
    let mut panes = Vec::new();
    let Some(sec) = secondary else {
        let dock_tabs: Vec<DockTab> = all_tabs
            .iter()
            .enumerate()
            .map(|(idx, t)| DockTab::new(ScopeId::from_raw(t.view_id.raw() + 1), idx as u32))
            .collect();
        let root = tree.set_root_tabs(dock_tabs);
        panes.push((root, EditorGroupId::Primary, all_tabs.to_vec(), true));
        return (tree, panes);
    };
    let primary_tabs: Vec<TabView> = sec
        .primary_view_ids
        .iter()
        .filter_map(|vid| all_tabs.iter().find(|t| t.view_id == *vid).cloned())
        .collect();
    let primary = if primary_tabs.is_empty() {
        all_tabs.to_vec()
    } else {
        primary_tabs
    };
    let p_tabs: Vec<DockTab> = primary
        .iter()
        .enumerate()
        .map(|(idx, t)| DockTab::new(ScopeId::from_raw(t.view_id.raw() + 1), idx as u32))
        .collect();
    let root = tree.set_root_tabs(p_tabs);
    let Some(first_sec) = sec.secondary_tabs.first() else {
        panes.push((root, EditorGroupId::Primary, primary, true));
        return (tree, panes);
    };
    let seed = DockTab::new(ScopeId::from_raw(first_sec.view_id.raw() + 1), 0);
    let dock_axis = match sec.axis {
        crate::workbench_app::controller::split_groups::SplitAxisKind::Horizontal => {
            SplitAxis::Horizontal
        }
        crate::workbench_app::controller::split_groups::SplitAxisKind::Vertical => {
            SplitAxis::Vertical
        }
    };
    if let Ok((first, second)) = tree.split_node(root, dock_axis, sec.ratio, seed, false) {
        for (idx, tab) in sec.secondary_tabs.iter().enumerate().skip(1) {
            let _ = tree.add_tab(
                second,
                DockTab::new(ScopeId::from_raw(tab.view_id.raw() + 1), idx as u32),
            );
        }
        panes.push((
            first,
            EditorGroupId::Primary,
            primary,
            sec.active_group == EditorGroupId::Primary,
        ));
        panes.push((
            second,
            EditorGroupId::Secondary,
            sec.secondary_tabs.clone(),
            sec.active_group == EditorGroupId::Secondary,
        ));
    } else {
        panes.push((root, EditorGroupId::Primary, primary, true));
    }
    (tree, panes)
}

/// Checks whether a leaf node currently contains zero tabs.
fn is_empty_leaf(tree: &DockTree, id: DockNodeId) -> bool {
    match tree.node(id) {
        Some(DockNode::Empty) => true,
        Some(DockNode::Tabs { tabs, .. }) => tabs.is_empty(),
        _ => false,
    }
}

fn first_seed_tab(plan: &CollapsedPlan) -> DockTab {
    match plan {
        CollapsedPlan::Leaf { tabs, .. } => tabs[0],
        CollapsedPlan::Split { first, .. } => first_seed_tab(first),
    }
}
