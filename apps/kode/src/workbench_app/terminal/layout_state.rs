// @author kongweiguang
#![deny(unsafe_code)]

//! Dual-dock placement (`Bottom` + `Right` + `EditorTab`) and binary terminal split tree.

use kode_terminal::TerminalSessionId;

/// Default height of the bottom terminal dock (`240.0` px).
#[cfg(test)]
pub(crate) const BOTTOM_TERMINAL_DEFAULT_H: f32 = 240.0;
/// Minimum height of the bottom terminal dock (`96.0` px).
#[cfg(test)]
pub(crate) const BOTTOM_TERMINAL_MIN_H: f32 = 96.0;
/// Default width of the right auxiliary terminal dock (`288.0` px).
#[cfg(test)]
pub(crate) const RIGHT_TERMINAL_DEFAULT_W: f32 = 288.0;
/// Minimum width of the right auxiliary terminal dock (`260.0` px).
#[cfg(test)]
pub(crate) const RIGHT_TERMINAL_MIN_W: f32 = 260.0;
/// Guaranteed minimum width reserved for the center editor (`320.0` px).
#[cfg(test)]
pub(crate) const EDITOR_MIN_W_FOR_TERMINAL: f32 = 320.0;
pub(crate) use crate::workbench_app::chrome::tokens::TERMINAL_COMMAND_BLOCK_GUTTER_PX as COMMAND_BLOCK_GUTTER_PX;

/// Dock slot hosting a terminal session without recreating its PTY process.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TerminalDockPlacement {
    #[default]
    Bottom,
    Right,
    EditorTab,
}

/// Orientation of a split branch inside a terminal dock or editor tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SplitAxis {
    Horizontal,
    Vertical,
}

/// Binary split tree containing live terminal session leaves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SplitNode {
    Leaf(TerminalSessionId),
    Branch {
        axis: SplitAxis,
        ratio: f32,
        first: Box<Self>,
        second: Box<Self>,
    },
}

/// Manages active leaf and split ratios (`0.15..=0.85`) for a terminal surface.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TerminalSplitTree {
    pub(crate) root: SplitNode,
    pub(crate) active_leaf: TerminalSessionId,
}

impl TerminalSplitTree {
    /// Creates a single-pane terminal tree.
    #[must_use]
    pub(crate) const fn single(id: TerminalSessionId) -> Self {
        Self {
            root: SplitNode::Leaf(id),
            active_leaf: id,
        }
    }

    /// Splits the active leaf along `axis` mounting `new_id` as the second child.
    pub(crate) fn split_active(&mut self, axis: SplitAxis, new_id: TerminalSessionId) -> bool {
        let target = self.active_leaf;
        if split_node(&mut self.root, target, axis, new_id) {
            self.active_leaf = new_id;
            true
        } else {
            false
        }
    }

    /// Removes `id` from the split tree, promoting its sibling branch when present.
    ///
    /// Returns the replacement active leaf, or `None` when `id` was the sole remaining leaf.
    pub(crate) fn remove_leaf(&mut self, id: TerminalSessionId) -> Option<TerminalSessionId> {
        let (next_root, removed) = remove_node(std::mem::replace(&mut self.root, SplitNode::Leaf(id)), id);
        let root = next_root?;
        self.root = root;
        if removed && self.active_leaf == id {
            self.active_leaf = first_leaf(&self.root);
        }
        Some(self.active_leaf)
    }

    /// Replaces `old` with `new` in place, preserving split axes and ratios on session restart.
    pub(crate) fn replace_leaf(&mut self, old: TerminalSessionId, new: TerminalSessionId) -> bool {
        if !replace_node_leaf(&mut self.root, old, new) {
            return false;
        }
        if self.active_leaf == old {
            self.active_leaf = new;
        }
        true
    }

    /// Returns all live session leaves in left-to-right / top-to-bottom visual order.
    #[must_use]
    pub(crate) fn leaves(&self) -> Vec<TerminalSessionId> {
        let mut out = Vec::new();
        collect_leaves(&self.root, &mut out);
        out
    }

    /// Returns the root split orientation when the tree contains at least two panes.
    #[must_use]
    pub(crate) const fn root_axis(&self) -> Option<SplitAxis> {
        match self.root {
            SplitNode::Branch { axis, .. } => Some(axis),
            SplitNode::Leaf(_) => None,
        }
    }

    /// Clamps split ratios into `0.15..=0.85` recursively.
    pub(crate) fn clamp_ratios(&mut self) {
        clamp_node_ratio(&mut self.root);
    }

    /// Reads the split ratio of the `divider_idx`-th branch in pre-order.
    #[must_use]
    pub(crate) fn ratio_at(&self, divider_idx: usize) -> Option<f32> {
        let mut remaining = divider_idx;
        find_branch_ratio(&self.root, &mut remaining)
    }

    /// Updates the `divider_idx`-th branch ratio clamped into `0.15..=0.85`.
    pub(crate) fn set_ratio_at(&mut self, divider_idx: usize, ratio: f32) -> bool {
        let mut remaining = divider_idx;
        let clamped = if ratio.is_finite() {
            ratio.clamp(0.15, 0.85)
        } else {
            0.5
        };
        set_branch_ratio(&mut self.root, &mut remaining, clamped)
    }

    /// Resets the `divider_idx`-th branch ratio back to an even `0.5` split.
    #[cfg(test)]
    pub(crate) fn reset_ratio_at(&mut self, divider_idx: usize) -> bool {
        self.set_ratio_at(divider_idx, 0.5)
    }

    /// Counts live session leaves inside this split tree.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn leaf_count(&self) -> usize {
        count_leaves(&self.root)
    }
}

/// Gutter projection for one OSC-133 command block anchored to a visible terminal row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandBlockRowView {
    pub(crate) block_id: u64,
    pub(crate) abs_row: u64,
    pub(crate) exit_code: Option<i32>,
    pub(crate) foldable: bool,
    pub(crate) folded: bool,
    pub(crate) hidden_lines: u64,
    pub(crate) duration_badge: Option<String>,
}

/// Consolidated WP-G1 UI/layout state owned by `TerminalSlot` to keep `terminal.rs` concise.
#[derive(Clone, Debug)]
pub(crate) struct TerminalExtras {
    pub(crate) menu_open: bool,
    pub(crate) menu_anchor: Option<(f32, f32)>,
    pub(crate) profile_menu_open: bool,
    pub(crate) split_tree: Option<TerminalSplitTree>,
    pub(crate) resize_debouncer: super::shell_escape::TerminalResizeDebouncer,
    pub(crate) find: super::find::TerminalFindState,
    pub(crate) command_blocks: kode_terminal::CommandBlockTracker,
    pub(crate) last_grid_scrollback: u32,
    pub(crate) hovered_link: Option<super::links::HoveredTerminalLink>,
}

impl Default for TerminalExtras {
    fn default() -> Self {
        Self {
            menu_open: false,
            menu_anchor: None,
            profile_menu_open: false,
            split_tree: None,
            resize_debouncer: super::shell_escape::TerminalResizeDebouncer::default(),
            find: super::find::TerminalFindState::default(),
            command_blocks: kode_terminal::CommandBlockTracker::new(512),
            last_grid_scrollback: 0,
            hovered_link: None,
        }
    }
}

/// Returns whether Bottom and Right terminal docks can be displayed simultaneously.
#[cfg(test)]
#[must_use]
pub(crate) fn can_show_dual_dock(viewport_width_px: f32, stripe_w: f32, panel_gap: f32) -> bool {
    viewport_width_px >= 2.0 * (stripe_w + panel_gap) + RIGHT_TERMINAL_MIN_W + panel_gap + EDITOR_MIN_W_FOR_TERMINAL
}

fn split_node(
    node: &mut SplitNode,
    target: TerminalSessionId,
    axis: SplitAxis,
    new_id: TerminalSessionId,
) -> bool {
    match node {
        SplitNode::Leaf(id) if *id == target => {
            *node = SplitNode::Branch {
                axis,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf(target)),
                second: Box::new(SplitNode::Leaf(new_id)),
            };
            true
        }
        SplitNode::Leaf(_) => false,
        SplitNode::Branch { first, second, .. } => {
            split_node(first, target, axis, new_id) || split_node(second, target, axis, new_id)
        }
    }
}

fn clamp_node_ratio(node: &mut SplitNode) {
    if let SplitNode::Branch {
        ratio,
        first,
        second,
        ..
    } = node
    {
        *ratio = if ratio.is_finite() {
            ratio.clamp(0.15, 0.85)
        } else {
            0.5
        };
        clamp_node_ratio(first);
        clamp_node_ratio(second);
    }
}

fn remove_node(node: SplitNode, target: TerminalSessionId) -> (Option<SplitNode>, bool) {
    match node {
        SplitNode::Leaf(id) if id == target => (None, true),
        SplitNode::Leaf(id) => (Some(SplitNode::Leaf(id)), false),
        SplitNode::Branch {
            axis,
            ratio,
            first,
            second,
        } => {
            let (next_first, rem_first) = remove_node(*first, target);
            if rem_first {
                return match next_first {
                    Some(f) => (
                        Some(SplitNode::Branch {
                            axis,
                            ratio,
                            first: Box::new(f),
                            second,
                        }),
                        true,
                    ),
                    None => (Some(*second), true),
                };
            }
            let (next_second, rem_second) = remove_node(*second, target);
            let removed = rem_second;
            let rebuilt = match (next_first, next_second) {
                (Some(f), Some(s)) => Some(SplitNode::Branch {
                    axis,
                    ratio,
                    first: Box::new(f),
                    second: Box::new(s),
                }),
                (Some(f), None) => Some(f),
                (None, Some(s)) => Some(s),
                (None, None) => None,
            };
            (rebuilt, removed)
        }
    }
}

fn replace_node_leaf(
    node: &mut SplitNode,
    old: TerminalSessionId,
    new: TerminalSessionId,
) -> bool {
    match node {
        SplitNode::Leaf(id) if *id == old => {
            *id = new;
            true
        }
        SplitNode::Leaf(_) => false,
        SplitNode::Branch { first, second, .. } => {
            replace_node_leaf(first, old, new) || replace_node_leaf(second, old, new)
        }
    }
}

fn first_leaf(node: &SplitNode) -> TerminalSessionId {
    match node {
        SplitNode::Leaf(id) => *id,
        SplitNode::Branch { first, .. } => first_leaf(first),
    }
}

fn collect_leaves(node: &SplitNode, out: &mut Vec<TerminalSessionId>) {
    match node {
        SplitNode::Leaf(id) => out.push(*id),
        SplitNode::Branch { first, second, .. } => {
            collect_leaves(first, out);
            collect_leaves(second, out);
        }
    }
}

fn find_branch_ratio(node: &SplitNode, remaining: &mut usize) -> Option<f32> {
    match node {
        SplitNode::Leaf(_) => None,
        SplitNode::Branch {
            ratio,
            first,
            second,
            ..
        } => {
            if *remaining == 0 {
                return Some(*ratio);
            }
            *remaining -= 1;
            find_branch_ratio(first, remaining).or_else(|| find_branch_ratio(second, remaining))
        }
    }
}

fn set_branch_ratio(node: &mut SplitNode, remaining: &mut usize, value: f32) -> bool {
    match node {
        SplitNode::Leaf(_) => false,
        SplitNode::Branch {
            ratio,
            first,
            second,
            ..
        } => {
            if *remaining == 0 {
                *ratio = value;
                return true;
            }
            *remaining -= 1;
            set_branch_ratio(first, remaining, value) || set_branch_ratio(second, remaining, value)
        }
    }
}

#[cfg(test)]
fn count_leaves(node: &SplitNode) -> usize {
    match node {
        SplitNode::Leaf(_) => 1,
        SplitNode::Branch { first, second, .. } => count_leaves(first) + count_leaves(second),
    }
}
