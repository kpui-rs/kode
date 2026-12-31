// @author kongweiguang
#![deny(unsafe_code)]

//! Lifecycle, truncation, wake, and zero-hit change tests for `SearchPanelController`.

use super::{SearchPanelController, SearchPanelState};
use kode_core::search::{GlobalSearchEngine, SearchQuery, SearchTruncationReason};
use kode_core::workspace::{FsEntry, WorkspaceFs, WorkspaceTree};
use std::io;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug)]
struct MemoryFs;

impl WorkspaceFs for MemoryFs {
    /// Returns a single fixed file for panel lifecycle assertions.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if relative_dir.is_empty() {
            Ok(vec![FsEntry::new("main.rs", false, 3)])
        } else {
            Ok(Vec::new())
        }
    }

    /// Returns one deterministic searchable body.
    fn read_file(&self, _relative_path: &str) -> io::Result<Vec<u8>> {
        Ok(b"hit".to_vec())
    }
}

/// Waits for a panel to reach a terminal state while polling only in-memory batches.
fn wait_for_complete(controller: &mut SearchPanelController) {
    let deadline = Instant::now() + Duration::from_secs(1);
    while controller.state() == SearchPanelState::Searching && Instant::now() < deadline {
        controller.poll_updates();
        thread::yield_now();
    }
}

/// Checks mount, replacement, close, and unmount lifecycle transitions.
#[test]
fn panel_query_replacement_and_close_cancel_owned_generations() {
    let engine = GlobalSearchEngine::new(Arc::new(MemoryFs), 2);
    let mut panel = SearchPanelController::mount(engine);
    assert_eq!(panel.state(), SearchPanelState::Closed);
    let first = panel
        .update_query(SearchQuery::new("hit"))
        .unwrap_or_else(|error| panic!("first query was rejected: {error}"));
    assert_eq!(panel.generation(), Some(first));
    wait_for_complete(&mut panel);
    assert_eq!(panel.state(), SearchPanelState::Complete);
    assert_eq!(panel.hits().len(), 1);
    let second = panel
        .update_query(SearchQuery::new("missing"))
        .unwrap_or_else(|error| panic!("replacement query was rejected: {error}"));
    assert!(second > first);
    wait_for_complete(&mut panel);
    assert!(panel.hits().is_empty());
    panel
        .close_panel()
        .unwrap_or_else(|error| panic!("panel did not close: {error}"));
    assert_eq!(panel.state(), SearchPanelState::Closed);
    let deadline = Instant::now() + Duration::from_secs(1);
    while panel.worker_counts().0 != panel.worker_counts().1 && Instant::now() < deadline {
        thread::yield_now();
    }
    let (started, finished, active) = panel.worker_counts();
    assert_eq!(started, finished);
    assert_eq!(active, 0);
    panel.unmount();
    assert!(panel.update_query(SearchQuery::new("hit")).is_err());
}

/// Assembles the global search controller directly from the workspace tree's source.
#[test]
fn panel_mounts_from_workspace_tree_search_source() {
    let workspace = WorkspaceTree::new("workspace", Arc::new(MemoryFs))
        .unwrap_or_else(|error| panic!("workspace could not mount: {error}"));
    let engine = GlobalSearchEngine::from_source(workspace.search_source(), 1);
    let mut panel = SearchPanelController::mount(engine);
    panel
        .update_query(SearchQuery::new("hit"))
        .unwrap_or_else(|error| panic!("workspace query was rejected: {error}"));
    wait_for_complete(&mut panel);
    assert_eq!(panel.hits().len(), 1);
    assert_eq!(panel.hits()[0].path, "main.rs");
}

/// Exposes the hard hit budget and truncation reason through panel completion metadata.
#[test]
fn panel_surfaces_explicit_search_truncation_metadata() {
    let engine = GlobalSearchEngine::with_retention_budget(Arc::new(MemoryFs), 1, 0, 0);
    let mut panel = SearchPanelController::mount(engine);
    panel
        .update_query(SearchQuery::new("hit"))
        .unwrap_or_else(|error| panic!("query was rejected: {error}"));
    wait_for_complete(&mut panel);
    assert!(panel.hits().is_empty());
    assert!(panel.metadata().truncated);
    assert_eq!(
        panel.metadata().truncation_reason,
        Some(SearchTruncationReason::HitLimit)
    );
}

/// Verifies that installing `AsyncWakeHandle` signals wakeup on background search completion.
#[test]
fn search_completion_signals_async_wake_handle() {
    let engine = GlobalSearchEngine::new(Arc::new(MemoryFs), 1);
    let mut panel = SearchPanelController::mount(engine);
    let wake = crate::fixture::host::AsyncWakeHandle::default();
    panel.set_wake_handle(wake.clone());
    panel
        .update_query(SearchQuery::new("hit"))
        .unwrap_or_else(|error| panic!("query was rejected: {error}"));
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut woke = false;
    while Instant::now() < deadline {
        if wake.take() {
            woke = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(woke, "search completion must trigger AsyncWakeHandle");
    wait_for_complete(&mut panel);
    assert_eq!(panel.hits().len(), 1);
}

#[test]
fn invalid_regex_clears_previous_hits_cancels_search_and_reports_error() {
    use kode_core::search::SearchQuery;

    let engine = GlobalSearchEngine::new(Arc::new(MemoryFs), 1);
    let mut panel = SearchPanelController::mount(engine);
    panel
        .update_query(SearchQuery::new("hit"))
        .unwrap_or_else(|error| panic!("valid query rejected: {error}"));
    wait_for_complete(&mut panel);
    assert_eq!(panel.state(), SearchPanelState::Complete);
    assert_eq!(panel.hits().len(), 1);
    assert!(panel.replace_enabled());

    // A subsequent invalid regex cancels prior work, clears stale hits, and keeps the error.
    let invalid = SearchQuery::new("[unclosed").with_regex(true);
    assert!(panel.update_query(invalid).is_err());
    assert!(
        panel.hits().is_empty(),
        "stale hits must be cleared on invalid regex"
    );
    assert_eq!(panel.state(), SearchPanelState::Closed);
    assert!(panel.generation().is_none());
    assert!(panel.regex_error().is_some());
    assert!(!panel.results_stale());
    assert!(!panel.replace_enabled());

    // A new valid query clears the error and re-enables replace.
    panel
        .update_query(SearchQuery::new("hit"))
        .unwrap_or_else(|error| panic!("recovery query rejected: {error}"));
    wait_for_complete(&mut panel);
    assert!(panel.regex_error().is_none());
    assert!(!panel.results_stale());
    assert!(panel.replace_enabled());
    assert_eq!(panel.hits().len(), 1);
}

#[test]
fn zero_hit_search_completion_reports_changed() {
    let engine = GlobalSearchEngine::new(Arc::new(MemoryFs), 1);
    let mut panel = SearchPanelController::mount(engine);
    panel
        .update_query(SearchQuery::new("nonexistent-pattern"))
        .unwrap_or_else(|error| panic!("query was rejected: {error}"));
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut observed_change = false;
    while panel.state() == SearchPanelState::Searching && Instant::now() < deadline {
        let outcome = panel.poll_outcome();
        if outcome.changed {
            observed_change = true;
        }
        thread::yield_now();
    }
    assert_eq!(panel.state(), SearchPanelState::Complete);
    assert!(panel.hits().is_empty());
    assert!(
        observed_change,
        "zero-hit completion must report changed == true"
    );
    assert!(!panel.poll_changed(), "idle post-completion poll is false");
}
