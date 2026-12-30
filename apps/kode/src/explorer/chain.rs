// @author kongweiguang
#![deny(unsafe_code)]

//! Single-child folder chain expansion (`expand_chain` / `sole_folder`) and collapse.

use std::collections::HashMap;

use kode_core::workspace::{WorkspaceError, WorkspaceTree};

/// Maximum single-child directory chain depth followed eagerly on load or compaction.
pub(super) const MAX_COMPACT_CHAIN_DEPTH: usize = 16;
/// Safety bound preventing pathologically deep single-child folder chains from stalling UI ticks.
pub(super) const MAX_EXPAND_CHAIN_DEPTH: usize = 64;

/// Returns the sole direct child directory of a loaded folder (non-symlink via `WorkspaceFs`).
#[must_use]
pub(super) fn sole_folder(workspace: &WorkspaceTree, directory: &str) -> Option<String> {
    workspace.sole_child_dir(directory).map(str::to_owned)
}

/// Expands `start` and every loaded sole-child directory directly beneath it in one step.
///
/// Returns `Some(unloaded_dir)` when the chain reaches a directory that still needs an async read
/// so the caller can continue following the chain once that read settles in `poll_updates`.
pub(super) fn expand_chain(
    workspace: &mut WorkspaceTree,
    pending_chains: &mut HashMap<String, usize>,
    start: &str,
) -> Result<Option<String>, WorkspaceError> {
    expand_chain_with_budget(workspace, pending_chains, start, MAX_EXPAND_CHAIN_DEPTH)
}

/// Expands `start` up to `max_depth` sole-child hops, preserving the remaining budget across async reads.
pub(super) fn expand_chain_with_budget(
    workspace: &mut WorkspaceTree,
    pending_chains: &mut HashMap<String, usize>,
    start: &str,
    max_depth: usize,
) -> Result<Option<String>, WorkspaceError> {
    let mut current = start.to_owned();
    let mut remaining = max_depth;
    while remaining > 0 {
        workspace.set_expanded(&current, true)?;
        if !workspace.is_loaded(&current) {
            pending_chains.insert(current.clone(), remaining);
            return Ok(Some(current));
        }
        let Some(next) = sole_folder(workspace, &current) else {
            return Ok(None);
        };
        remaining = remaining.saturating_sub(1);
        current = next;
    }
    Ok(None)
}

/// Collapses `directory` and walks up its non-root sole-folder chain so a compacted row closes cleanly.
///
/// Stops as soon as an ancestor is the workspace root or holds siblings (files or extra folders),
/// matching what `compact_tree_rows` renders on that single compacted row.
pub(super) fn collapse_chain_ancestors(
    workspace: &mut WorkspaceTree,
    directory: &str,
) -> Result<(), WorkspaceError> {
    let mut current = directory.to_owned();
    for _ in 0..MAX_EXPAND_CHAIN_DEPTH {
        if current.is_empty() {
            break;
        }
        workspace.collapse_dir(&current)?;
        let Some(parent) = parent_dir(&current) else {
            break;
        };
        if parent.is_empty() {
            break;
        }
        // Only walk up while `current` is the sole child directory of `parent`.
        if workspace.sole_child_dir(parent) != Some(current.as_str()) {
            break;
        }
        current = parent.to_owned();
    }
    Ok(())
}

/// Expands loaded ancestors of `path` and returns unloaded ancestors requiring async reads.
pub(super) fn load_ancestors(
    workspace: &mut WorkspaceTree,
    path: &str,
) -> Result<Vec<String>, WorkspaceError> {
    let mut unloaded = Vec::new();
    let parents: Vec<_> = path
        .match_indices('/')
        .rev()
        .map(|(i, _)| &path[..i])
        .collect();
    for dir in parents.into_iter().chain(std::iter::once("")) {
        if workspace.is_loaded(dir) {
            workspace.set_expanded(dir, true)?;
        } else {
            unloaded.push(dir.to_owned());
        }
    }
    Ok(unloaded)
}

/// Expands loaded ancestors top-down toward `target` and returns the first unloaded directory.
pub(super) fn next_unloaded_ancestor(
    workspace: &mut WorkspaceTree,
    target: &str,
) -> Result<Option<String>, WorkspaceError> {
    let parent = target.rsplit_once('/').map_or("", |(p, _)| p);
    let chain: Vec<_> = std::iter::once("")
        .chain(parent.match_indices('/').map(|(i, _)| &parent[..i]))
        .chain(std::iter::once(parent).filter(|p| !p.is_empty()))
        .collect();
    for dir in chain {
        if workspace.is_loaded(dir) {
            workspace.set_expanded(dir, true)?;
        } else {
            return Ok(Some(dir.to_owned()));
        }
    }
    Ok(None)
}

/// Returns the parent workspace-relative directory, or `None` when `path` is empty.
fn parent_dir(path: &str) -> Option<&str> {
    if path.is_empty() {
        return None;
    }
    Some(path.rsplit_once('/').map_or("", |(parent, _)| parent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::workspace::{FsEntry, WorkspaceFs};
    use std::io;
    use std::sync::Arc;

    #[derive(Debug)]
    struct ChainFs;

    impl WorkspaceFs for ChainFs {
        fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
            match relative_dir {
                "" => Ok(vec![
                    FsEntry::new("a", true, 0),
                    FsEntry::new("README.md", false, 1),
                ]),
                "a" => Ok(vec![FsEntry::new("b", true, 0)]),
                "a/b" => Ok(vec![FsEntry::new("c", true, 0)]),
                "a/b/c" => Ok(vec![FsEntry::new("leaf.rs", false, 1)]),
                "empty" => Ok(Vec::new()),
                _ => Ok(Vec::new()),
            }
        }

        fn read_file(&self, _relative_path: &str) -> io::Result<Vec<u8>> {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
        }
    }

    #[test]
    fn expand_chain_follows_loaded_sole_folders_and_collapse_closes_whole_chain() {
        let mut ws = WorkspaceTree::new("repo", Arc::new(ChainFs))
            .unwrap_or_else(|e| panic!("workspace init failed: {e}"));
        ws.expand_dir("").unwrap_or_else(|e| panic!("{e}"));
        ws.expand_dir("a").unwrap_or_else(|e| panic!("{e}"));
        ws.expand_dir("a/b").unwrap_or_else(|e| panic!("{e}"));
        ws.expand_dir("a/b/c").unwrap_or_else(|e| panic!("{e}"));
        collapse_chain_ancestors(&mut ws, "a/b/c").unwrap_or_else(|e| panic!("{e}"));
        assert!(!ws.is_expanded("a"));
        assert!(!ws.is_expanded("a/b"));
        assert!(!ws.is_expanded("a/b/c"));
        assert!(ws.is_expanded(""));

        let mut pending = HashMap::new();
        let needed = expand_chain(&mut ws, &mut pending, "a").unwrap_or_else(|e| panic!("{e}"));
        assert!(needed.is_none());
        assert!(ws.is_expanded("a"));
        assert!(ws.is_expanded("a/b"));
        assert!(ws.is_expanded("a/b/c"));
        assert!(pending.is_empty());
    }

    #[test]
    fn expand_chain_stops_at_unloaded_dir_and_records_continuation() {
        let mut ws = WorkspaceTree::new("repo", Arc::new(ChainFs))
            .unwrap_or_else(|e| panic!("workspace init failed: {e}"));
        ws.expand_dir("").unwrap_or_else(|e| panic!("{e}"));
        ws.collapse_dir("a").unwrap_or_else(|e| panic!("{e}"));
        let mut pending = HashMap::new();
        let needed = expand_chain(&mut ws, &mut pending, "a").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(needed.as_deref(), Some("a"));
        assert!(pending.contains_key("a"));
        assert!(ws.is_expanded("a"));
    }

    #[test]
    fn toggle_directory_drills_async_empty_chain_to_deepest_non_empty_folder() {
        let mut ws = WorkspaceTree::new("repo", Arc::new(ChainFs))
            .unwrap_or_else(|e| panic!("workspace init failed: {e}"));
        ws.expand_dir("").unwrap_or_else(|e| panic!("{e}"));
        let mut ctrl = crate::explorer::ExplorerController::mount(ws)
            .unwrap_or_else(|e| panic!("mount failed: {e}"));
        assert!(
            ctrl.toggle_directory("a")
                .unwrap_or_else(|e| panic!("toggle failed: {e}"))
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while ctrl.has_pending() && std::time::Instant::now() < deadline {
            for res in ctrl.poll_updates() {
                res.unwrap_or_else(|e| panic!("poll failed: {e}"));
            }
            if ctrl.has_pending() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        assert!(!ctrl.has_pending(), "async chain expansion did not settle");
        let rows = crate::explorer::compact_tree_rows(&ctrl.snapshot().rows);
        assert!(
            rows.iter()
                .any(|r| r.path == "a/b/c" && r.label == "a/b/c" && r.expanded),
            "expected compacted a/b/c row, got: {rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.path == "a/b/c/leaf.rs"),
            "expected leaf.rs visible after single click on a, got: {rows:?}"
        );
    }
}
