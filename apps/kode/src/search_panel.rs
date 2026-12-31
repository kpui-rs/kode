// @author kongweiguang

#![allow(unreachable_pub, reason = "WP-27 wires these app-private adapters into the window")]

//! Generation-aware global search panel controller and bounded result state.

pub(crate) mod dirty_overlay;
pub(crate) mod modal_state;
pub(crate) mod replace;
pub(crate) mod replace_regex;
pub(crate) mod single_line_input;
pub(crate) mod view_state;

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

/// Outcome of draining ready batches from the active search subscription.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchPollOutcome {
    /// Newly accepted hits retained by the panel controller.
    pub accepted_hits: usize,
    /// Whether any visible projection metadata, hit count, or lifecycle state changed.
    pub changed: bool,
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

impl SearchPanelError {
    /// Returns whether this error represents invalid regex syntax during live typing.
    #[must_use]
    pub(crate) const fn is_invalid_pattern(&self) -> bool {
        matches!(self, Self::Search(SearchError::InvalidPattern { .. }))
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
    /// Last query error (typically an invalid regex) displayed inline after clearing stale hits.
    regex_error: Option<String>,
    /// True only when displayed `hits` predate a rejected newer pattern (cleared on invalid regex).
    results_stale: bool,
    /// False while the last query is invalid, so Replace cannot act on stale results.
    replace_enabled: bool,
    /// Monotonic generation bumped whenever hits, metadata, or lifecycle state changes.
    result_gen: u64,
    /// Shared dirty-buffer & untitled-document snapshot overlay layered over disk search.
    dirty_overlay: Option<dirty_overlay::DirtyOverlayHandle>,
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
            regex_error: None,
            results_stale: false,
            replace_enabled: false,
            result_gen: 1,
            dirty_overlay: None,
        }
    }

    /// Attaches the shared dirty-buffer and untitled-document overlay handle.
    pub(crate) fn set_dirty_overlay(&mut self, overlay: dirty_overlay::DirtyOverlayHandle) {
        self.dirty_overlay = Some(overlay);
    }

    /// Returns a cloned handle to the dirty-buffer overlay, if configured.
    #[must_use]
    pub(crate) fn dirty_overlay(&self) -> Option<&dirty_overlay::DirtyOverlayHandle> {
        self.dirty_overlay.as_ref()
    }

    /// Installs the coalesced wake handle signaled as soon as search batches enqueue.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    /// Cancels prior work, starts a new generation, and clears the previous result snapshot.
    ///
    /// An invalid regex cancels any in-flight scan, clears stale hits and metadata, marks the
    /// panel `Closed` (never stuck searching), retains the syntax error, and disables Replace.
    pub fn update_query(
        &mut self,
        query: SearchQuery,
    ) -> Result<SearchGeneration, SearchPanelError> {
        if !self.mounted {
            return Err(SearchPanelError::Unmounted);
        }
        let query_for_untitled = query.clone();
        let subscription = match self.engine.start_search(query) {
            Ok(subscription) => subscription,
            Err(error) => {
                if let SearchError::InvalidPattern { pattern } = &error {
                    let prev_err = self.regex_error.clone();
                    let had_state = !self.hits.is_empty()
                        || self.state != SearchPanelState::Closed
                        || self.generation.is_some()
                        || self.subscription.is_some()
                        || self.results_stale
                        || self.replace_enabled;
                    if let Some(old) = self.subscription.take() {
                        old.cancel();
                    }
                    let _ = self.engine.close_panel();
                    self.generation = None;
                    self.hits.clear();
                    self.metadata = SearchPanelMetadata::default();
                    self.state = SearchPanelState::Closed;
                    let detail = replace_regex::validate_regex_syntax_detail(pattern)
                        .unwrap_or_else(|| format!("invalid regular-expression pattern: {pattern}"));
                    self.regex_error = Some(detail);
                    self.results_stale = false;
                    self.replace_enabled = false;
                    if had_state || prev_err != self.regex_error {
                        self.result_gen = self.result_gen.saturating_add(1);
                    }
                } else if self.replace_enabled {
                    self.replace_enabled = false;
                    self.result_gen = self.result_gen.saturating_add(1);
                }
                return Err(SearchPanelError::Search(error));
            }
        };
        if let Some(old) = self.subscription.take() {
            old.cancel();
        }
        self.generation = None;
        self.hits.clear();
        self.metadata = SearchPanelMetadata::default();
        self.state = SearchPanelState::Closed;

        if let Some(overlay) = &self.dirty_overlay
            && !kode_core::search::GlobFilter::new(&query_for_untitled.include_globs, &[])
                .has_includes()
        {
            let untitled_hits = overlay.search_untitled_hits(&query_for_untitled);
            if !untitled_hits.is_empty() {
                self.metadata.hit_count = untitled_hits.len();
                self.hits.extend(untitled_hits);
            }
        }

        let generation = subscription.generation();
        self.subscription = Some(match self.wake.clone() {
            Some(wake) => wrap_with_wake(subscription, wake)?,
            None => ActiveSubscription::Direct(subscription),
        });
        self.generation = Some(generation);
        self.state = SearchPanelState::Searching;
        self.regex_error = None;
        self.results_stale = false;
        self.replace_enabled = true;
        self.result_gen = self.result_gen.saturating_add(1);
        Ok(generation)
    }

    /// Drains ready batches and accepts only the controller's latest generation and hard budget.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Retained for SearchPanelController unit tests")
    )]
    pub fn poll_updates(&mut self) -> usize {
        self.poll_outcome().accepted_hits
    }

    /// Drains ready batches and returns whether any visible search state or metadata changed.
    pub fn poll_changed(&mut self) -> bool {
        self.poll_outcome().changed
    }

    /// Drains ready batches and reports both accepted hits and any projection state transition.
    pub fn poll_outcome(&mut self) -> SearchPollOutcome {
        let Some(subscription) = &self.subscription else {
            return SearchPollOutcome::default();
        };
        let prev_state = self.state;
        let prev_metadata = self.metadata;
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
        let changed = accepted > 0 || self.state != prev_state || self.metadata != prev_metadata;
        if changed {
            self.result_gen = self.result_gen.saturating_add(1);
        }
        SearchPollOutcome {
            accepted_hits: accepted,
            changed,
        }
    }

    /// Appends additional multi-root search hits discovered across secondary `.code-workspace` folders.
    pub(crate) fn append_extra_hits(&mut self, mut extra: Vec<SearchHit>) {
        if !extra.is_empty() {
            self.hits.append(&mut extra);
            self.result_gen = self.result_gen.saturating_add(1);
        }
    }

    /// Returns the monotonic generation bumped whenever search hits or state change.
    #[must_use]
    pub(crate) const fn result_gen(&self) -> u64 {
        self.result_gen
    }

    /// Returns the typed regex error from the most recent rejected query, if any.
    #[must_use]
    pub fn regex_error(&self) -> Option<&str> {
        self.regex_error.as_deref()
    }

    /// Returns whether the displayed hits predate a rejected newer pattern.
    #[must_use]
    pub const fn results_stale(&self) -> bool {
        self.results_stale
    }

    /// Returns whether Replace may act on the currently displayed hits.
    #[must_use]
    pub const fn replace_enabled(&self) -> bool {
        self.replace_enabled
    }

    #[allow(dead_code, reason = "The native workbench host renders accepted search hits from this snapshot.")]
    #[must_use]
    pub fn hits(&self) -> &[SearchHit] { &self.hits }
    #[allow(dead_code, reason = "The native workbench host displays bounded search completion metadata.")]
    #[must_use]
    pub const fn metadata(&self) -> SearchPanelMetadata { self.metadata }
    #[allow(dead_code, reason = "The native workbench host renders open, searching, and completed panel states.")]
    #[must_use]
    pub const fn state(&self) -> SearchPanelState { self.state }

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
        self.regex_error = None;
        self.results_stale = false;
        self.replace_enabled = false;
        self.result_gen = self.result_gen.saturating_add(1);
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
mod tests;
