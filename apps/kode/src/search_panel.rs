// @author kongweiguang

#![allow(
    unreachable_pub,
    reason = "WP-27 wires these app-private adapters into the window"
)]

//! Generation-aware global search panel controller and bounded result state.

use kode_core::search::SearchSubscription;
use kode_core::search::{
    GlobalSearchEngine, MAX_RETAINED_SEARCH_BYTES, MAX_RETAINED_SEARCH_HITS, SearchBatch,
    SearchError, SearchGeneration, SearchHit, SearchQuery, SearchTruncationReason,
};
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Duration;

use crate::fixture::host::AsyncWakeHandle;

const SEARCH_WAKE_CHANNEL_CAPACITY: usize = 64;
const SEARCH_WAKE_POLL_INTERVAL: Duration = Duration::from_millis(25);

enum ActiveSubscription {
    Direct(SearchSubscription),
    Woken {
        receiver: Receiver<SearchBatch>,
        cancel: Arc<AtomicBool>,
    },
}

impl ActiveSubscription {
    fn try_recv(&self) -> Result<Option<SearchBatch>, TryRecvError> {
        match self {
            Self::Direct(sub) => sub.try_recv(),
            Self::Woken { receiver, .. } => match receiver.try_recv() {
                Ok(batch) => Ok(Some(batch)),
                Err(TryRecvError::Empty) => Ok(None),
                Err(TryRecvError::Disconnected) => Err(TryRecvError::Disconnected),
            },
        }
    }

    fn cancel(&self) {
        match self {
            Self::Direct(sub) => sub.cancel(),
            Self::Woken { cancel, .. } => cancel.store(true, Ordering::Release),
        }
    }
}

/// Spawns a bounded forwarding thread that wakes the host immediately when a batch arrives.
fn wrap_with_wake(
    subscription: SearchSubscription,
    wake: AsyncWakeHandle,
) -> Result<ActiveSubscription, SearchPanelError> {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let (sender, receiver) = mpsc::sync_channel(SEARCH_WAKE_CHANNEL_CAPACITY);
    thread::Builder::new()
        .name(format!("kode-search-wake-{}", subscription.generation().0))
        .spawn(move || {
            while !worker_cancel.load(Ordering::Acquire) {
                match subscription.recv_timeout(SEARCH_WAKE_POLL_INTERVAL) {
                    Ok(Some(batch)) => {
                        if worker_cancel.load(Ordering::Acquire) {
                            break;
                        }
                        let is_complete = batch.complete;
                        if sender.send(batch).is_err() {
                            break;
                        }
                        wake.notify();
                        if is_complete {
                            break;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        })
        .map_err(|error| SearchPanelError::Search(SearchError::ThreadSpawn(error)))?;
    Ok(ActiveSubscription::Woken { receiver, cancel })
}

/// Visible lifecycle state for one global search panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchPanelState {
    /// The panel is closed and no search generation is subscribed.
    #[default]
    Closed,
    /// The active generation is still scanning files.
    Searching,
    /// The active generation delivered its completion batch.
    Complete,
}

/// Cumulative completion details displayed beside global search results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchPanelMetadata {
    /// Whether a configured or hard result budget stopped the search early.
    pub truncated: bool,
    /// First limit that stopped retaining matches.
    pub truncation_reason: Option<SearchTruncationReason>,
    /// Cumulative retained hit payload, including hit records and their strings.
    pub retained_bytes: usize,
    /// Cumulative number of retained hits.
    pub hit_count: usize,
    /// Number of visited files.
    pub files_scanned: usize,
    /// Files skipped because their content contained a NUL byte.
    pub files_skipped_binary: usize,
    /// Files skipped because their content was not valid UTF-8.
    pub files_skipped_invalid_utf8: usize,
    /// File or directory reads that failed.
    pub files_unreadable: usize,
    /// Dirty snapshots that changed before their matches could be published.
    pub dirty_revisions_dropped: usize,
}

/// Search panel lifecycle failure.
#[derive(Debug)]
pub enum SearchPanelError {
    /// A new query was submitted after the panel controller was unmounted.
    Unmounted,
    /// The global search engine could not start or stop a generation.
    Search(SearchError),
}

impl std::fmt::Display for SearchPanelError {
    /// Formats the panel lifecycle failure.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unmounted => f.write_str("search panel controller is unmounted"),
            Self::Search(error) => write!(f, "search engine failed: {error}"),
        }
    }
}

impl std::error::Error for SearchPanelError {}

/// Bridges search generations to a pollable, hard-bounded panel view model.
pub struct SearchPanelController {
    engine: GlobalSearchEngine,
    subscription: Option<ActiveSubscription>,
    wake: Option<AsyncWakeHandle>,
    generation: Option<SearchGeneration>,
    hits: Vec<SearchHit>,
    metadata: SearchPanelMetadata,
    state: SearchPanelState,
    mounted: bool,
}

impl std::fmt::Debug for SearchPanelController {
    /// Reports panel state and active generation without exposing file contents.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchPanelController")
            .field("state", &self.state)
            .field("generation", &self.generation)
            .field("metadata", &self.metadata)
            .field("mounted", &self.mounted)
            .finish_non_exhaustive()
    }
}

impl SearchPanelController {
    /// Mounts a closed panel around its owned background search engine.
    #[must_use]
    pub fn mount(engine: GlobalSearchEngine) -> Self {
        Self {
            engine,
            subscription: None,
            wake: None,
            generation: None,
            hits: Vec::new(),
            metadata: SearchPanelMetadata::default(),
            state: SearchPanelState::Closed,
            mounted: true,
        }
    }

    /// Installs the coalesced wake handle signaled as soon as search batches enqueue.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    /// Cancels prior work, starts a new generation, and clears the previous result snapshot.
    pub fn update_query(
        &mut self,
        query: SearchQuery,
    ) -> Result<SearchGeneration, SearchPanelError> {
        if !self.mounted {
            return Err(SearchPanelError::Unmounted);
        }
        if let Some(old) = self.subscription.take() {
            old.cancel();
        }
        self.engine
            .cancel_active()
            .map_err(SearchPanelError::Search)?;
        self.generation = None;
        self.hits.clear();
        self.metadata = SearchPanelMetadata::default();
        self.state = SearchPanelState::Closed;

        let subscription = self
            .engine
            .start_search(query)
            .map_err(SearchPanelError::Search)?;
        let generation = subscription.generation();
        self.subscription = Some(match self.wake.clone() {
            Some(wake) => wrap_with_wake(subscription, wake)?,
            None => ActiveSubscription::Direct(subscription),
        });
        self.generation = Some(generation);
        self.state = SearchPanelState::Searching;
        Ok(generation)
    }

    /// Drains ready batches and accepts only the controller's latest generation and hard budget.
    pub fn poll_updates(&mut self) -> usize {
        let Some(subscription) = &self.subscription else {
            return 0;
        };
        let mut accepted = 0_usize;
        while let Ok(Some(batch)) = subscription.try_recv() {
            if Some(batch.generation) != self.generation {
                continue;
            }
            let remaining_hits = MAX_RETAINED_SEARCH_HITS.saturating_sub(self.hits.len());
            let remaining_bytes =
                MAX_RETAINED_SEARCH_BYTES.saturating_sub(self.metadata.retained_bytes);
            let mut accepted_bytes = 0_usize;
            let mut panel_limit = None;
            let mut retained = Vec::new();
            for hit in batch.hits {
                if retained.len() >= remaining_hits {
                    panel_limit = Some(SearchTruncationReason::HitLimit);
                    break;
                }
                let payload_bytes = size_of::<SearchHit>()
                    .saturating_add(hit.path.len())
                    .saturating_add(hit.matched_text.len());
                if payload_bytes > remaining_bytes.saturating_sub(accepted_bytes) {
                    panel_limit = Some(SearchTruncationReason::ByteLimit);
                    break;
                }
                accepted_bytes = accepted_bytes.saturating_add(payload_bytes);
                retained.push(hit);
            }
            accepted = accepted.saturating_add(retained.len());
            self.hits.extend(retained);
            let files_scanned = if batch.complete {
                batch.files_scanned
            } else {
                self.metadata
                    .files_scanned
                    .saturating_add(batch.files_scanned)
            };
            self.metadata = SearchPanelMetadata {
                truncated: batch.truncated || panel_limit.is_some(),
                truncation_reason: panel_limit.or(batch.truncation_reason),
                retained_bytes: if panel_limit.is_some() {
                    self.metadata.retained_bytes.saturating_add(accepted_bytes)
                } else {
                    batch.retained_bytes.min(MAX_RETAINED_SEARCH_BYTES)
                },
                hit_count: if panel_limit.is_some() {
                    self.hits.len()
                } else {
                    batch.hit_count.min(MAX_RETAINED_SEARCH_HITS)
                },
                files_scanned,
                files_skipped_binary: batch.files_skipped_binary,
                files_skipped_invalid_utf8: batch.files_skipped_invalid_utf8,
                files_unreadable: batch.files_unreadable,
                dirty_revisions_dropped: batch.dirty_revisions_dropped,
            };
            if batch.complete {
                self.state = SearchPanelState::Complete;
            }
        }
        accepted
    }

    /// Returns the accepted hit snapshot to the interactive search panel view.
    #[allow(
        dead_code,
        reason = "The native workbench host renders accepted search hits from this snapshot."
    )]
    #[must_use]
    pub fn hits(&self) -> &[SearchHit] {
        &self.hits
    }

    /// Returns cumulative result metadata for the interactive search panel view.
    #[allow(
        dead_code,
        reason = "The native workbench host displays bounded search completion metadata."
    )]
    #[must_use]
    pub const fn metadata(&self) -> SearchPanelMetadata {
        self.metadata
    }

    /// Returns the panel lifecycle state for the interactive workbench host.
    #[allow(
        dead_code,
        reason = "The native workbench host renders open, searching, and completed panel states."
    )]
    #[must_use]
    pub const fn state(&self) -> SearchPanelState {
        self.state
    }

    /// Returns the active generation, if the panel has started a query.
    #[cfg(test)]
    #[must_use]
    pub const fn generation(&self) -> Option<SearchGeneration> {
        self.generation
    }

    /// Returns worker termination counters for lifecycle diagnostics and tests.
    #[cfg(test)]
    #[must_use]
    pub fn worker_counts(&self) -> (usize, usize, usize) {
        (
            self.engine.workers_started(),
            self.engine.workers_finished(),
            self.engine.active_workers(),
        )
    }

    /// Cancels the active search and drops queued panel results without joining its worker.
    pub fn close_panel(&mut self) -> Result<(), SearchError> {
        if let Some(old) = self.subscription.take() {
            old.cancel();
        }
        self.engine.close_panel()?;
        self.generation = None;
        self.hits.clear();
        self.metadata = SearchPanelMetadata::default();
        self.state = SearchPanelState::Closed;
        Ok(())
    }

    /// Closes the panel and marks the controller unavailable for future queries.
    pub fn unmount(&mut self) {
        if !self.mounted {
            return;
        }
        let _ = self.close_panel();
        self.mounted = false;
    }
}

impl Drop for SearchPanelController {
    /// Cancels panel work when the owning view model is dropped.
    fn drop(&mut self) {
        self.unmount();
    }
}

#[cfg(test)]
mod tests {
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
}
