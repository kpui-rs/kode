// @author kongweiguang
#![deny(unsafe_code)]

//! Unified semantic `NodeKey` helpers for split editor panes, tab bars, surfaces, and dividers.

use kpui::prelude::NodeKey;

use super::super::super::common::key;
#[cfg(test)]
use crate::workbench_app::controller::split_groups::EditorGroupId;

/// Deterministic semantic key for the root split divider (`split_id == 0`).
pub(crate) const SPLIT_DIVIDER_KEY: NodeKey = NodeKey::from_str("kode/editor/split-divider");

/// Returns the semantic container key for an arbitrary `pane_id`.
#[must_use]
pub(crate) const fn pane_node_key(pane_id: u32) -> NodeKey {
    match pane_id {
        0 => key("kode/editor/split/primary"),
        1 => key("kode/editor/split/secondary"),
        _ => key("kode/editor/pane").child(pane_id as u64),
    }
}

/// Returns the semantic tab-bar key for an arbitrary `pane_id`.
#[must_use]
pub(crate) const fn pane_tabbar_key(pane_id: u32) -> NodeKey {
    match pane_id {
        0 => key("kode/editor/split/primary/tabbar"),
        1 => key("kode/editor/split/secondary/tabbar"),
        _ => key("kode/editor/pane").child(pane_id as u64).child(1),
    }
}

/// Returns the semantic code-surface key for an arbitrary `pane_id`.
#[must_use]
pub(crate) const fn pane_surface_key(pane_id: u32) -> NodeKey {
    match pane_id {
        0 => key("kode/editor/split/primary/surface"),
        1 => key("kode/editor/split/secondary/surface"),
        _ => key("kode/editor/pane").child(pane_id as u64).child(2),
    }
}

/// Returns the semantic visible-lines container key for `pane_id`.
#[must_use]
pub(crate) const fn pane_lines_key(pane_id: u32) -> NodeKey {
    pane_surface_key(pane_id).child(10)
}

/// Returns the semantic scrollbar overlay key for `pane_id`.
#[must_use]
pub(crate) const fn pane_scrollbar_key(pane_id: u32) -> NodeKey {
    pane_surface_key(pane_id).child(30)
}

/// Returns the semantic divider handle key for `split_id`.
///
/// Split `0` maps to `SPLIT_DIVIDER_KEY` so single-split runtime queries stay stable.
#[must_use]
pub(crate) const fn pane_divider_key(split_id: u32) -> NodeKey {
    match split_id {
        0 => SPLIT_DIVIDER_KEY,
        _ => SPLIT_DIVIDER_KEY.child(split_id as u64),
    }
}

/// Returns the semantic container key for one legacy 2-pane split group.
#[cfg(test)]
#[must_use]
pub(crate) const fn split_pane_node_key(group: EditorGroupId) -> NodeKey {
    pane_node_key(group.raw() as u32)
}

/// Returns the semantic tab-bar key for one legacy 2-pane split group.
#[cfg(test)]
#[must_use]
pub(crate) const fn split_tabbar_node_key(group: EditorGroupId) -> NodeKey {
    pane_tabbar_key(group.raw() as u32)
}

/// Returns the semantic code-surface key for one legacy 2-pane split group.
#[cfg(test)]
#[must_use]
pub(crate) const fn split_surface_node_key(group: EditorGroupId) -> NodeKey {
    pane_surface_key(group.raw() as u32)
}
