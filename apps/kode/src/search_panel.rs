// @author kongweiguang

#![allow(
    unreachable_pub,
    reason = "WP-27 wires these app-private adapters into the window"
)]

//! Generation-aware global search panel controller and result state.

use kode_core::search::{
    GlobalSearchEngine, SearchError, SearchGeneration, SearchHit, SearchQuery, SearchSubscription,
};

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

/// Bridges search engine generations to a pollable panel view model.
pub struct SearchPanelController {
    engine: GlobalSearchEngine,
    subscription: Option<SearchSubscription>,
    generation: Option<SearchGeneration>,
    hits: Vec<SearchHit>,
    state: SearchPanelState,
    mounted: bool,
}

impl std::fmt::Debug for SearchPanelController {
    /// Reports panel state and active generation without exposing file contents.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchPanelController")
            .field("state", &self.state)
            .field("generation", &self.generation)
            .field("hit_count", &self.hits.len())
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
            generation: None,
            hits: Vec::new(),
            state: SearchPanelState::Closed,
            mounted: true,
        }
    }

    /// Starts a new query generation and clears hits from the previous query.
    pub fn update_query(
        &mut self,
        query: SearchQuery,
    ) -> Result<SearchGeneration, SearchPanelError> {
        if !self.mounted {
            return Err(SearchPanelError::Unmounted);
        }
        let subscription = self
            .engine
            .start_search(query)
            .map_err(SearchPanelError::Search)?;
        let generation = subscription.generation();
        self.subscription = Some(subscription);
        self.generation = Some(generation);
        self.hits.clear();
        self.state = SearchPanelState::Searching;
        Ok(generation)
    }

    /// Drains ready batches, accepting only the controller's latest generation.
    pub fn poll_updates(&mut self) -> usize {
        let Some(subscription) = &self.subscription else {
            return 0;
        };
        let mut accepted = 0;
        while let Ok(Some(batch)) = subscription.try_recv() {
            if Some(batch.generation) != self.generation {
                continue;
            }
            accepted += batch.hits.len();
            self.hits.extend(batch.hits);
            if batch.complete {
                self.state = SearchPanelState::Complete;
            }
        }
        accepted
    }

    /// Returns the accepted hit snapshot for display.
    #[must_use]
    pub fn hits(&self) -> &[SearchHit] {
        &self.hits
    }

    /// Returns the panel state after the latest polling pass.
    #[must_use]
    pub const fn state(&self) -> SearchPanelState {
        self.state
    }

    /// Returns the active generation, if the panel has started a query.
    #[must_use]
    pub const fn generation(&self) -> Option<SearchGeneration> {
        self.generation
    }

    /// Returns worker termination counters for lifecycle diagnostics and tests.
    #[must_use]
    pub fn worker_counts(&self) -> (usize, usize, usize) {
        (
            self.engine.workers_started(),
            self.engine.workers_finished(),
            self.engine.active_workers(),
        )
    }

    /// Cancels the active search and drops queued panel results.
    pub fn close_panel(&mut self) -> Result<(), SearchError> {
        self.subscription = None;
        self.engine.close_panel()?;
        self.generation = None;
        self.hits.clear();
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
    use kode_core::search::{GlobalSearchEngine, SearchQuery};
    use kode_core::workspace::{FsEntry, WorkspaceFs};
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

    /// Checks mount, update, stale-generation replacement, close, and unmount transitions.
    #[test]
    fn panel_query_replacement_and_close_cancel_owned_generations() {
        let engine = GlobalSearchEngine::new(Arc::new(MemoryFs), 2);
        let mut panel = SearchPanelController::mount(engine);
        assert_eq!(panel.state(), SearchPanelState::Closed);
        let first = panel
            .update_query(SearchQuery::new("hit"))
            .unwrap_or_else(|error| panic!("first query was rejected: {error}"));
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
        let (started, finished, active) = panel.worker_counts();
        assert_eq!(started, finished);
        assert_eq!(active, 0);
        panel.unmount();
        assert!(panel.update_query(SearchQuery::new("hit")).is_err());
    }
}
