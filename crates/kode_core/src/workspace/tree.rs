// @author kongweiguang

//! Lazy filesystem projection over the public KPUI virtual tree model.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use kpui::data::{TreeNodeData, VirtualTree};
use kpui::types::RowKey;

use crate::search::SearchSource;

use super::generations::DirectoryGenerationTracker;
use super::gitignore::{GitignoreMatcher, IgnoreTraversal};
use super::io::{DirectoryExpansionRequest, PreparedDirectory, WorkspaceIoContext};
use super::types::{
    FsChangeEvent, FsEntry, GitFileStatus, WorkspaceEntry, WorkspaceError, join_relative,
    normalize_relative_path, parent_relative,
};

mod expansion;

/// Filesystem-backed lazy tree with persistent normalized-path row keys.
#[derive(Clone)]
pub struct WorkspaceTree {
    fs: Arc<dyn SearchSource>,
    root_key: RowKey,
    tree: VirtualTree,
    entries: HashMap<RowKey, WorkspaceEntry>,
    path_keys: HashMap<String, RowKey>,
    key_paths: HashMap<RowKey, String>,
    children: HashMap<String, Vec<String>>,
    loaded_dirs: HashSet<String>,
    git_status: HashMap<String, GitFileStatus>,
    matcher: GitignoreMatcher,
    generations: DirectoryGenerationTracker,
    ignore_traversal: IgnoreTraversal,
}

impl fmt::Debug for WorkspaceTree {
    /// Summarizes live model size and expansion state.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkspaceTree")
            .field("entry_count", &self.entries.len())
            .field("loaded_dirs", &self.loaded_dirs)
            .field("tree", &self.tree)
            .finish_non_exhaustive()
    }
}

impl WorkspaceTree {
    /// Creates a root-only projection without walking any workspace descendants.
    pub fn new(
        root_label: impl Into<String>,
        fs: Arc<dyn SearchSource>,
    ) -> Result<Self, WorkspaceError> {
        let root_label = root_label.into();
        let mut result = Self {
            fs,
            root_key: RowKey::from_non_zero(std::num::NonZeroU64::MIN),
            tree: VirtualTree::new(),
            entries: HashMap::new(),
            path_keys: HashMap::new(),
            key_paths: HashMap::new(),
            children: HashMap::new(),
            loaded_dirs: HashSet::new(),
            git_status: HashMap::new(),
            matcher: GitignoreMatcher::new(),
            generations: DirectoryGenerationTracker::new(),
            ignore_traversal: IgnoreTraversal::RespectRules,
        };
        let root_key = result.key_for("");
        result.root_key = root_key;
        let root = WorkspaceEntry {
            path: String::new(),
            label: root_label,
            is_dir: true,
            len: 0,
            status: GitFileStatus::Clean,
        };
        result
            .tree
            .insert_node(TreeNodeData::new(root_key, root.label.clone()).with_has_children(true))?;
        result.entries.insert(root_key, root);
        result.children.insert(String::new(), Vec::new());
        Ok(result)
    }

    /// Returns the root row key.
    #[must_use]
    pub fn root_key(&self) -> RowKey {
        self.root_key
    }

    /// Returns the shared in-memory `VirtualTree` projection.
    #[must_use]
    pub const fn virtual_tree(&self) -> &VirtualTree {
        &self.tree
    }

    /// Returns the public flat rows produced by `kpui_data::VirtualTree`.
    #[must_use]
    pub fn visible_rows(&self) -> &[kpui::data::FlatTreeEntry] {
        self.tree.visible()
    }

    /// Returns persistent tree selection state owned by `kpui_data`.
    #[must_use]
    pub const fn selection(&self) -> &kpui::data::TreeSelection {
        self.tree.selection()
    }

    /// Returns the most recent public `TreeEditBatch` produced by the virtual tree.
    #[must_use]
    pub fn last_edit_batch(&self) -> Option<&kpui::data::TreeEditBatch> {
        self.tree.last_edit_batch()
    }

    /// Returns cached metadata for a normalized path if it has been projected.
    #[must_use]
    pub fn entry(&self, path: &str) -> Option<&WorkspaceEntry> {
        let path = normalize_relative_path(path).ok()?;
        let key = self.path_keys.get(&path)?;
        self.entries.get(key)
    }

    /// Returns cached metadata for one persistent row key if it has been projected.
    #[must_use]
    pub fn entry_by_key(&self, key: RowKey) -> Option<&WorkspaceEntry> {
        self.entries.get(&key)
    }

    /// Returns the stable row key previously allocated for a normalized path.
    #[must_use]
    pub fn row_key(&self, path: &str) -> Option<RowKey> {
        self.path_keys
            .get(&normalize_relative_path(path).ok()?)
            .copied()
    }

    /// Returns all currently projected paths in deterministic order.
    #[must_use]
    pub fn known_paths(&self) -> Vec<String> {
        let mut paths: Vec<_> = self
            .entries
            .values()
            .map(|entry| entry.path.clone())
            .collect();
        paths.sort();
        paths
    }

    /// Captures filesystem and ignore state so a worker can read without locking the live model.
    #[must_use]
    pub fn io_context(&self) -> WorkspaceIoContext {
        WorkspaceIoContext {
            fs: self.fs.clone(),
            matcher: self.matcher.clone(),
            generations: self.generations.clone(),
            traversal: self.ignore_traversal,
        }
    }

    /// Returns the shared filesystem source used by global search assembly.
    #[must_use]
    pub fn search_source(&self) -> Arc<dyn SearchSource> {
        Arc::clone(&self.fs)
    }

    /// Sets the shared Explorer ignore policy used by subsequent I/O snapshots.
    pub fn set_ignore_traversal(&mut self, traversal: IgnoreTraversal) {
        self.ignore_traversal = traversal;
    }

    /// Returns the current Explorer ignore policy.
    #[must_use]
    pub const fn ignore_traversal(&self) -> IgnoreTraversal {
        self.ignore_traversal
    }

    /// Captures a request-time generation before asynchronous directory work starts.
    pub fn begin_expansion(
        &self,
        directory: &str,
    ) -> Result<DirectoryExpansionRequest, WorkspaceError> {
        let directory = normalize_relative_path(directory)?;
        let generation = self.generations.begin(Path::new(&directory))?;
        Ok(DirectoryExpansionRequest::new(
            self.io_context(),
            directory,
            generation,
        ))
    }

    /// Loads or refreshes exactly one directory's direct children and marks it expanded.
    ///
    /// Synchronous test/fixture entry point. Asynchronous callers drive
    /// [`Self::apply_prepared_if_current`] directly and control expansion through
    /// [`Self::set_expanded`] so a collapsed directory stays collapsed across refreshes.
    pub fn expand_dir(&mut self, directory: &str) -> Result<(), WorkspaceError> {
        let prepared = self.begin_expansion(directory)?.prepare()?;
        self.apply_prepared(prepared)?;
        self.set_expanded(directory, true)?;
        Ok(())
    }

    /// Applies a prepared listing, silently discarding stale asynchronous results.
    pub fn apply_prepared(&mut self, prepared: PreparedDirectory) -> Result<(), WorkspaceError> {
        let _ = self.apply_prepared_if_current(prepared)?;
        Ok(())
    }

    /// Returns `false` without mutation when a newer directory request supersedes this result.
    pub fn apply_prepared_if_current(
        &mut self,
        prepared: PreparedDirectory,
    ) -> Result<bool, WorkspaceError> {
        let directory = normalize_relative_path(&prepared.directory)?;
        let current = self.generations.current(Path::new(&directory));
        let generation = prepared.generation;
        if current != Some(generation) && !(generation.is_legacy() && current.is_none()) {
            return Ok(false);
        }
        let Some(directory_key) = self.path_keys.get(&directory).copied() else {
            return Err(WorkspaceError::InvalidRelativePath(directory));
        };
        if !self
            .entries
            .get(&directory_key)
            .is_some_and(WorkspaceEntry::is_dir)
        {
            return Err(WorkspaceError::InvalidRelativePath(directory));
        }
        if let Some(contents) = &prepared.ignore_contents {
            self.matcher.add_file(&directory, contents)?;
        } else {
            self.matcher.remove_file(&directory)?;
        }
        // Auto-expand only the first time a directory is materialised. Re-listing an
        // already-loaded directory (watcher refresh, ignore-policy reload) must preserve
        // the user's current collapse state instead of re-opening it.
        let was_loaded = self.loaded_dirs.contains(&directory);
        self.refresh_children(directory, directory_key, prepared.entries)?;
        if !was_loaded
            && self
                .tree
                .node(directory_key)
                .is_some_and(|node| !node.is_expanded())
        {
            self.tree.expand(directory_key)?;
        }
        Ok(true)
    }

    /// Applies a filesystem event batch to already loaded parent directories only.
    pub fn apply_change_batch(&mut self, events: &[FsChangeEvent]) -> Result<(), WorkspaceError> {
        let mut affected = BTreeSet::new();
        for event in events {
            match event {
                FsChangeEvent::Created(path) | FsChangeEvent::Modified(path) => {
                    let path = normalize_relative_path(path)?;
                    affected.insert(parent_relative(&path).to_owned());
                }
                FsChangeEvent::Removed(path) => {
                    let path = normalize_relative_path(path)?;
                    self.git_status.remove(&path);
                    affected.insert(parent_relative(&path).to_owned());
                }
                FsChangeEvent::Renamed { from, to } => {
                    let from = normalize_relative_path(from)?;
                    let to = normalize_relative_path(to)?;
                    self.git_status.remove(&from);
                    self.git_status.remove(&to);
                    affected.insert(parent_relative(&from).to_owned());
                    affected.insert(parent_relative(&to).to_owned());
                }
            }
        }
        for directory in affected {
            if !self.loaded_dirs.contains(&directory) {
                continue;
            }
            let prepared = self.begin_expansion(&directory)?.prepare()?;
            self.apply_prepared(prepared)?;
        }
        Ok(())
    }

    /// Updates one path's Git badge without changing its persistent row identity.
    pub fn set_git_status(
        &mut self,
        path: &str,
        status: GitFileStatus,
    ) -> Result<(), WorkspaceError> {
        let path = normalize_relative_path(path)?;
        self.git_status.insert(path.clone(), status);
        if let Some(key) = self.path_keys.get(&path).copied()
            && let Some(entry) = self.entries.get_mut(&key)
        {
            entry.status = status;
        }
        Ok(())
    }

    /// Returns whether one directory has been loaded at least once.
    #[must_use]
    pub fn is_loaded(&self, directory: &str) -> bool {
        normalize_relative_path(directory).is_ok_and(|path| self.loaded_dirs.contains(&path))
    }

    /// Allocates a deterministic nonzero row key and retains it after deletion as a tombstone.
    fn key_for(&mut self, path: &str) -> RowKey {
        if let Some(key) = self.path_keys.get(path) {
            return *key;
        }
        let mut probe = 0_u64;
        loop {
            let candidate = stable_path_hash(path, probe);
            if let Some(key) = RowKey::new(candidate)
                && self.key_paths.get(&key).is_none_or(|known| known == path)
            {
                self.path_keys.insert(path.to_owned(), key);
                self.key_paths.insert(key, path.to_owned());
                return key;
            }
            probe = probe.wrapping_add(1);
        }
    }

    /// Reconciles one loaded parent with a fresh direct-child listing.
    fn refresh_children(
        &mut self,
        directory: String,
        parent_key: RowKey,
        entries: Vec<FsEntry>,
    ) -> Result<(), WorkspaceError> {
        let mut incoming = HashMap::with_capacity(entries.len());
        for fs_entry in entries {
            let path = join_relative(&directory, fs_entry.name())?;
            incoming.insert(path, fs_entry);
        }
        let previous = self.children.get(&directory).cloned().unwrap_or_default();
        for path in previous.iter().filter(|path| !incoming.contains_key(*path)) {
            if let Some(key) = self.path_keys.get(path).copied()
                && self.tree.node(key).is_some()
            {
                self.tree.remove_subtree(key)?;
            }
            self.forget_live_subtree(path);
            self.git_status.remove(path);
        }
        let mut current = Vec::with_capacity(incoming.len());
        let mut ordered_paths: Vec<_> = incoming.keys().cloned().collect();
        ordered_paths.sort_by(|left, right| {
            let left_dir = incoming.get(left).is_some_and(FsEntry::is_dir);
            let right_dir = incoming.get(right).is_some_and(FsEntry::is_dir);
            right_dir.cmp(&left_dir).then_with(|| left.cmp(right))
        });
        // Gather every brand-new (or re-created) child and insert them under the parent
        // in one `insert_children_batch` call. This turns the previous per-child
        // `insert_node` storm (one full projection rebuild per file) into a single
        // rebuild per directory, eliminating the O(children * visible_rows) cost.
        let mut new_children: Vec<TreeNodeData> = Vec::new();
        for path in ordered_paths {
            let Some(fs_entry) = incoming.get(&path) else {
                continue;
            };
            let key = self.key_for(&path);
            let status = self
                .git_status
                .get(&path)
                .copied()
                .unwrap_or(GitFileStatus::Clean);
            let next = WorkspaceEntry {
                label: fs_entry.name().to_owned(),
                path: path.clone(),
                is_dir: fs_entry.is_dir(),
                len: fs_entry.byte_len(),
                status,
            };
            let existing = self.entries.get(&key).cloned();
            if let Some(old) = existing {
                if old.is_dir != next.is_dir {
                    if self.tree.node(key).is_some() {
                        self.tree.remove_subtree(key)?;
                    }
                    self.forget_live_subtree(&path);
                    new_children.push(Self::child_node(parent_key, key, &next, false));
                } else if old.label != next.label {
                    self.tree.set_label(key, next.label.clone())?;
                }
            } else {
                let expanded = self.loaded_dirs.contains(&next.path);
                new_children.push(Self::child_node(parent_key, key, &next, expanded));
            }
            self.entries.insert(key, next);
            current.push(path);
        }
        if !new_children.is_empty() {
            // A nonempty batch advances the revision and rebuilds the projection once.
            // An empty batch is change-free; `WorkspaceTree` holds no paired
            // `VirtualIndex`, so those changes need no further application.
            let _ = self
                .tree
                .insert_children_batch(Some(parent_key), new_children)?;
        }
        self.children.insert(directory.clone(), current);
        self.loaded_dirs.insert(directory);
        Ok(())
    }

    /// Builds one child `TreeNodeData` with its persistent key and initial expansion state.
    fn child_node(
        parent_key: RowKey,
        key: RowKey,
        entry: &WorkspaceEntry,
        expanded: bool,
    ) -> TreeNodeData {
        TreeNodeData::new(key, entry.label.clone())
            .with_parent(Some(parent_key))
            .with_has_children(entry.is_dir)
            .with_expanded(expanded)
    }

    /// Removes all live metadata below a deleted path while keeping allocated path keys stable.
    fn forget_live_subtree(&mut self, root: &str) {
        let prefix = if root.is_empty() {
            String::new()
        } else {
            format!("{root}/")
        };
        let removed: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.path == root || entry.path.starts_with(&prefix))
            .map(|(key, entry)| (*key, entry.path.clone()))
            .collect();
        for (key, path) in removed {
            self.entries.remove(&key);
            self.children.remove(&path);
            self.loaded_dirs.remove(&path);
            self.git_status.remove(&path);
            self.generations.forget(Path::new(&path));
        }
    }
}

/// Stable nonzero FNV-1a path hash with deterministic collision probes.
fn stable_path_hash(path: &str, probe: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in path.bytes().chain(probe.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

#[cfg(test)]
mod tests;
