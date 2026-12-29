// @author kongweiguang

//! Directory expansion helpers that keep `VirtualTree` the single expansion owner.
//!
//! Before D7, `ExplorerController` kept a separate `collapsed: BTreeSet<String>` that
//! filtered the projection while `VirtualTree` also tracked expansion, so the two could
//! diverge. These helpers let the controller mutate tree disclosure directly, removing
//! that shadow state.

use kpui::data::TreeNodeData;

use super::super::types::{WorkspaceError, normalize_relative_path};
use super::WorkspaceTree;

impl WorkspaceTree {
    /// Returns whether one projected directory is currently expanded in the virtual tree.
    #[must_use]
    pub fn is_expanded(&self, directory: &str) -> bool {
        normalize_relative_path(directory)
            .ok()
            .and_then(|path| self.path_keys.get(&path).copied())
            .and_then(|key| self.tree.node(key))
            .is_some_and(TreeNodeData::is_expanded)
    }

    /// Sets one projected directory's expansion without touching the filesystem.
    ///
    /// Expansion state lives solely in [`VirtualTree`](kpui::data::VirtualTree); this
    /// replaces the former controller-side `collapsed` shadow set so exactly one owner
    /// remains. Returns `true` when the state actually changed. Unknown paths are a
    /// no-op so callers can expand best-effort ancestor chains.
    pub fn set_expanded(
        &mut self,
        directory: &str,
        expanded: bool,
    ) -> Result<bool, WorkspaceError> {
        let directory = normalize_relative_path(directory)?;
        let Some(key) = self.path_keys.get(&directory).copied() else {
            return Ok(false);
        };
        let Some(node) = self.tree.node(key) else {
            return Ok(false);
        };
        if node.is_expanded() == expanded {
            return Ok(false);
        }
        if expanded {
            self.tree.expand(key)?;
        } else {
            self.tree.collapse(key)?;
        }
        Ok(true)
    }

    /// Collapses one projected directory while keeping its loaded children cached.
    pub fn collapse_dir(&mut self, directory: &str) -> Result<bool, WorkspaceError> {
        self.set_expanded(directory, false)
    }

    /// Flips one projected directory's expansion and returns the new expanded state.
    pub fn toggle_expanded(&mut self, directory: &str) -> Result<bool, WorkspaceError> {
        let next = !self.is_expanded(directory);
        self.set_expanded(directory, next)?;
        Ok(next)
    }

    /// Returns the sole direct child path when a loaded directory holds exactly one subdirectory.
    ///
    /// Returns `None` if the directory is unloaded, empty, contains any file, or has multiple
    /// entries. `WorkspaceFs::read_dir` skips symlinks, so returned folders cannot form link loops.
    #[must_use]
    pub fn sole_child_dir(&self, directory: &str) -> Option<&str> {
        let directory = normalize_relative_path(directory).ok()?;
        if !self.loaded_dirs.contains(&directory) {
            return None;
        }
        let children = self.children.get(&directory)?;
        let [only] = children.as_slice() else {
            return None;
        };
        let entry = self.entry(only)?;
        entry.is_dir().then_some(only.as_str())
    }

    /// Returns the current virtual-tree projection revision.
    ///
    /// Batched directory loads advance this once per directory, not once per file, so
    /// acceptance tests can mechanically prove the `O(N^2)` insert storm is gone.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.tree
            .last_edit_batch()
            .map_or(0, |batch| batch.new_rev().0)
    }
}
