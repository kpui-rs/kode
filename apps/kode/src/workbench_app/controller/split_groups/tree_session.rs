// @author kongweiguang
#![deny(unsafe_code)]

//! Session snapshot encoding and decoding for recursive split pane trees.

use std::collections::BTreeMap;

use kode_core::services::ViewId;

use super::tree::SplitTreeState;
use super::tree_node::{PaneId, PaneTabsState, SplitAxisKind, SplitId, SplitTreeNode};
use super::{DEFAULT_SPLIT_RATIO, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO};

/// Serializable tree topology capturing arbitrary nested split axes and ratios.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SessionSplitNode {
    Pane { index: usize },
    Split {
        axis: SplitAxisKind,
        ratio: f32,
        first: Box<Self>,
        second: Box<Self>,
    },
}

/// Serializable tab membership and active selection for one leaf pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionPaneSnapshot {
    pub(crate) tabs: Vec<usize>,
    pub(crate) active: Option<usize>,
    pub(crate) scroll_line: u64,
    pub(crate) scroll_col: usize,
}

/// Full recursive split snapshot suitable for session save/restore.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SessionSplitSnapshot {
    pub(crate) tree: SessionSplitNode,
    pub(crate) panes: Vec<SessionPaneSnapshot>,
    pub(crate) focused_index: usize,
}

/// Serializes the full split tree, pane tab lists, scroll offsets, and focused pane.
#[must_use]
pub(super) fn encode_snapshot(
    state: &SplitTreeState,
    slot_of: impl Fn(ViewId) -> Option<usize>,
) -> SessionSplitSnapshot {
    let order = state.pane_order();
    let panes = order
        .iter()
        .map(|&id| {
            let Some(p) = state.pane(id) else {
                return SessionPaneSnapshot {
                    tabs: Vec::new(),
                    active: None,
                    scroll_line: 0,
                    scroll_col: 0,
                };
            };
            SessionPaneSnapshot {
                tabs: p.tab_order.iter().copied().filter_map(&slot_of).collect(),
                active: p.active_view.and_then(&slot_of),
                scroll_line: p.scroll_line,
                scroll_col: p.scroll_col,
            }
        })
        .collect();
    let focused_index = order.iter().position(|&p| p == state.focused()).unwrap_or(0);
    SessionSplitSnapshot {
        tree: encode_session_node(state.root(), &order),
        panes,
        focused_index,
    }
}

/// Restores a split tree from a serialized snapshot, skipping missing views cleanly.
#[must_use]
pub(super) fn decode_snapshot(
    snap: &SessionSplitSnapshot,
    view_of: impl Fn(usize) -> Option<ViewId>,
) -> SplitTreeState {
    let mut next_split = 0_u32;
    let mut tree = decode_session_node(&snap.tree, &mut next_split);
    let mut panes = BTreeMap::new();
    for (idx, p) in snap.panes.iter().enumerate() {
        let id = PaneId(idx as u32);
        let mut st = PaneTabsState::new(id);
        for &slot in &p.tabs {
            if let Some(vid) = view_of(slot)
                && !st.tab_order.contains(&vid)
            {
                st.tab_order.push(vid);
            }
        }
        st.active_view = p
            .active
            .and_then(&view_of)
            .filter(|v| st.tab_order.contains(v))
            .or_else(|| st.tab_order.last().copied());
        st.scroll_line = p.scroll_line;
        st.scroll_col = p.scroll_col;
        panes.insert(id, st);
    }
    let ids = tree.panes();
    for id in ids {
        let missing_or_empty = panes.get(&id).is_none_or(PaneTabsState::is_empty);
        if missing_or_empty && panes.len() > 1 && tree.remove_leaf(id) {
            panes.remove(&id);
        }
    }
    let remaining = tree.panes();
    if remaining.is_empty() {
        return SplitTreeState::new();
    }
    // Enforce exact bijection between `tree` leaves and `panes` entries on corrupt snapshots.
    panes.retain(|id, _| remaining.contains(id));
    for &id in &remaining {
        panes.entry(id).or_insert_with(|| PaneTabsState::new(id));
    }
    let desired_focus = PaneId(snap.focused_index as u32);
    let focused = if panes.contains_key(&desired_focus) {
        desired_focus
    } else {
        remaining[0]
    };
    let next_pane_id = remaining
        .iter()
        .map(|p| p.0.saturating_add(1))
        .max()
        .unwrap_or(1);
    SplitTreeState::from_parts(tree, panes, focused, next_pane_id, next_split)
}

fn encode_session_node(node: &SplitTreeNode, order: &[PaneId]) -> SessionSplitNode {
    match node {
        SplitTreeNode::Pane(id) => SessionSplitNode::Pane {
            index: order.iter().position(|p| p == id).unwrap_or(0),
        },
        SplitTreeNode::Split {
            axis,
            ratio,
            first,
            second,
            ..
        } => SessionSplitNode::Split {
            axis: *axis,
            ratio: *ratio,
            first: Box::new(encode_session_node(first, order)),
            second: Box::new(encode_session_node(second, order)),
        },
    }
}

fn decode_session_node(node: &SessionSplitNode, next_split: &mut u32) -> SplitTreeNode {
    match node {
        SessionSplitNode::Pane { index } => SplitTreeNode::Pane(PaneId(*index as u32)),
        SessionSplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let id = SplitId(*next_split);
            *next_split = next_split.saturating_add(1);
            let clamped = if ratio.is_finite() {
                ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
            } else {
                DEFAULT_SPLIT_RATIO
            };
            SplitTreeNode::Split {
                id,
                axis: *axis,
                ratio: clamped,
                first: Box::new(decode_session_node(first, next_split)),
                second: Box::new(decode_session_node(second, next_split)),
            }
        }
    }
}
