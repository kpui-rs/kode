// @author kongweiguang

//! Generation-aware publication and shared ignore-policy integration tests.

use std::sync::Arc;

use crate::workspace::{FsEntry, IgnoreTraversal, WorkspacePool, WorkspaceTree};

use super::MemoryFs;

/// Publishes only the newest result when two asynchronous expansions complete out of order.
#[test]
fn stale_prepared_directory_is_discarded() {
    let fs = Arc::new(MemoryFs::default());
    if let Ok(mut dirs) = fs.dirs.lock() {
        dirs.insert(String::new(), vec![FsEntry::new("dir", true, 0)]);
        dirs.insert("dir".to_string(), vec![FsEntry::new("old.rs", false, 1)]);
    }
    let mut workspace = WorkspaceTree::new("workspace", fs.clone())
        .unwrap_or_else(|error| panic!("workspace: {error}"));
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root: {error}"));
    let first = workspace
        .begin_expansion("dir")
        .unwrap_or_else(|error| panic!("first request: {error}"));
    let stale = first
        .prepare()
        .unwrap_or_else(|error| panic!("stale read: {error}"));
    if let Ok(mut dirs) = fs.dirs.lock() {
        dirs.insert("dir".to_string(), vec![FsEntry::new("new.rs", false, 1)]);
    }
    let second = workspace
        .begin_expansion("dir")
        .unwrap_or_else(|error| panic!("second request: {error}"));
    let fresh = second
        .prepare()
        .unwrap_or_else(|error| panic!("fresh read: {error}"));
    assert!(
        workspace
            .apply_prepared_if_current(fresh)
            .unwrap_or_else(|error| panic!("fresh apply: {error}"))
    );
    assert!(
        !workspace
            .apply_prepared_if_current(stale)
            .unwrap_or_else(|error| panic!("stale apply: {error}"))
    );
    assert!(workspace.entry("dir/old.rs").is_none());
    assert!(workspace.entry("dir/new.rs").is_some());
}

/// Executes request-generation-bound expansion on the shared fixed-size worker pool.
#[test]
fn directory_expansion_has_a_bounded_pool_entry_point() {
    let fs = Arc::new(MemoryFs::default());
    if let Ok(mut dirs) = fs.dirs.lock() {
        dirs.insert(String::new(), vec![FsEntry::new("dir", true, 0)]);
        dirs.insert("dir".to_string(), vec![FsEntry::new("file.rs", false, 1)]);
    }
    let mut workspace =
        WorkspaceTree::new("workspace", fs).unwrap_or_else(|error| panic!("workspace: {error}"));
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root: {error}"));
    let pool = WorkspacePool::new(1).unwrap_or_else(|error| panic!("pool: {error}"));
    let request = workspace
        .begin_expansion("dir")
        .unwrap_or_else(|error| panic!("request: {error}"));
    let receiver = request
        .prepare_with_pool(&pool)
        .unwrap_or_else(|error| panic!("submit: {error}"));
    let prepared = receiver
        .recv_timeout(std::time::Duration::from_secs(1))
        .unwrap_or_else(|error| panic!("receive: {error}"))
        .unwrap_or_else(|error| panic!("prepare: {error}"));
    assert_eq!(prepared.generation(), request.generation());
    assert_eq!(pool.thread_count(), 1);
    assert!(
        workspace
            .apply_prepared_if_current(prepared)
            .unwrap_or_else(|error| panic!("apply: {error}"))
    );
}

/// Allows explicit ignored-directory browsing without ever exposing Git metadata.
#[test]
fn explorer_ignore_policy_has_explicit_browse_opt_in() {
    let fs = Arc::new(MemoryFs::default());
    if let Ok(mut dirs) = fs.dirs.lock() {
        dirs.insert(
            String::new(),
            vec![
                FsEntry::new("target", true, 0),
                FsEntry::new(".git", true, 0),
            ],
        );
    }
    let mut workspace =
        WorkspaceTree::new("workspace", fs).unwrap_or_else(|error| panic!("workspace: {error}"));
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root: {error}"));
    assert!(workspace.entry("target").is_none());
    workspace.set_ignore_traversal(IgnoreTraversal::BrowseIgnored);
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("browsed root: {error}"));
    assert!(workspace.entry("target").is_some());
    assert!(workspace.entry(".git").is_none());
}
