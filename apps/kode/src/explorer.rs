// @author kongweiguang

#![allow(
    unreachable_pub,
    reason = "WP-27 wires these app-private adapters into the window"
)]

//! Asynchronous explorer controller and immutable row snapshots for the Kode workbench.

mod chain;
mod compact;
mod error;
pub(crate) mod filter;
pub(crate) mod name_input;
#[allow(dead_code, reason = "WP-27 wires these app-private adapters into the window")]
mod navigation;
#[allow(dead_code, reason = "Integration Owner wires Explorer right-click ops into controller.rs.")]
pub(crate) mod ops;
#[allow(dead_code, reason = "Integration Owner wires RecentProjectsService into project_switcher.rs.")]
pub(crate) mod recent;
mod refresh;
pub(crate) mod scroll_anchor;
mod selection;
pub(crate) mod speed_search;
pub(crate) mod viewport;

pub use self::compact::{compact_tree_rows, is_dirty_status, propagate_dirty_status};
pub use self::error::ExplorerError;
#[allow(unused_imports, reason = "Integration Owner wires Explorer keyboard nav into input.rs.")]
pub use self::navigation::{ExplorerKey, ExplorerKeyOutcome, handle_explorer_key};

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;

use kode_core::workspace::{
    FsChangeEvent, GitFileStatus, IgnoreTraversal, QuickOpenIndex, QuickOpenMatch, WorkspaceError,
    WorkspaceTree,
};
use kpui::types::RowKey;

use self::refresh::{
    PendingExpansion, collect_refresh_targets, drain_completed, enqueue_refresh_target,
    is_ancestor_or_self, normalize_dir_path, spawn_expansion,
};
use crate::fixture::host::AsyncWakeHandle;

/// One explorer row ready for a KPUI `SlotWriter` emission pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplorerRow {
    /// Stable persistent row identity.
    pub key: RowKey,
    /// Normalized workspace-relative path.
    pub path: String,
    /// Visible row label.
    pub label: String,
    /// Tree indentation level.
    pub depth: u16,
    /// Whether the directory is expanded.
    pub expanded: bool,
    /// Whether the row can be expanded.
    pub has_children: bool,
    /// Git status for the trailing badge.
    pub status: GitFileStatus,
    /// Compact badge text or `None` for clean rows.
    pub badge: Option<&'static str>,
    /// Whether this path is the current Explorer selection.
    pub selected: bool,
    /// Whether any descendant entry carries an active dirty Git status.
    pub dirty_descendant: bool,
}

/// Read-only explorer projection produced without filesystem access.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExplorerSnapshot {
    /// Visible preorder rows in the current tree projection.
    pub rows: Vec<ExplorerRow>,
}

/// Bridges lazy workspace projection and quick-open ranking to a UI-friendly view model.
pub struct ExplorerController {
    workspace: WorkspaceTree,
    quick_open: QuickOpenIndex,
    pending: Vec<PendingExpansion>,
    pending_refresh: VecDeque<String>,
    pending_chains: HashMap<String, usize>,
    selection: selection::ExplorerSelection,
    speed_search: speed_search::SpeedSearchState,
    pending_locate: Option<String>,
    wake: Option<AsyncWakeHandle>,
    mounted: bool,
    index_gen: u64,
    rename_history: VecDeque<(u64, String, String)>,
}

impl std::fmt::Debug for ExplorerController {
    /// Reports lifecycle state and outstanding directory work.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExplorerController")
            .field("mounted", &self.mounted)
            .field("pending_expansions", &self.pending.len())
            .field("selected", &self.selection.primary())
            .field("workspace", &self.workspace)
            .finish_non_exhaustive()
    }
}

impl ExplorerController {
    /// Mounts a controller around an already-created root-only workspace projection.
    pub fn mount(workspace: WorkspaceTree) -> Result<Self, ExplorerError> {
        let paths = workspace.known_paths();
        let quick_open = QuickOpenIndex::new(paths.into_iter().filter(|p| !p.is_empty()))?;
        Ok(Self {
            workspace,
            quick_open,
            pending: Vec::new(),
            pending_refresh: VecDeque::new(),
            pending_chains: HashMap::new(),
            selection: selection::ExplorerSelection::default(),
            speed_search: speed_search::SpeedSearchState::default(),
            pending_locate: None,
            wake: None,
            mounted: true,
            index_gen: 1,
            rename_history: VecDeque::new(),
        })
    }

    /// Installs the coalesced wake handle signaled after directory expansion enqueues results.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    /// Queues one direct-directory read, deferring behind pending or ancestor refreshes.
    pub fn request_expand(&mut self, directory: impl Into<String>) -> Result<(), ExplorerError> {
        if !self.mounted {
            return Err(ExplorerError::Unmounted);
        }
        let raw = directory.into();
        let normalized = normalize_dir_path(&raw);
        let blocked_by_inflight = self
            .pending
            .iter()
            .any(|item| !item.cancelled && is_ancestor_or_self(&item.directory, &normalized));
        if !self.pending_refresh.is_empty() || blocked_by_inflight {
            enqueue_refresh_target(
                &self.workspace,
                &self.pending,
                &mut self.pending_refresh,
                &normalized,
            );
            return Ok(());
        }
        self.request_expand_internal(raw, false)
    }

    /// Queues a direct read and follows sole-child dirs up to `MAX_COMPACT_CHAIN_DEPTH`.
    pub fn request_expand_chain(&mut self, directory: impl Into<String>) -> Result<(), ExplorerError> {
        let dir = normalize_dir_path(&directory.into());
        if self.workspace.is_loaded(&dir) {
            let next = chain::expand_chain_with_budget(
                &mut self.workspace, &mut self.pending_chains, &dir, chain::MAX_COMPACT_CHAIN_DEPTH,
            )?;
            return next.map_or(Ok(()), |n| self.request_expand(n));
        }
        self.pending_chains.insert(dir.clone(), chain::MAX_COMPACT_CHAIN_DEPTH);
        self.request_expand(dir)
    }

    /// Spawns one directory worker that signals `wake` immediately after enqueuing results.
    fn request_expand_internal(
        &mut self,
        directory: impl Into<String>,
        is_refresh: bool,
    ) -> Result<(), ExplorerError> {
        if !self.mounted {
            return Err(ExplorerError::Unmounted);
        }
        let directory = directory.into();
        let Some(wake) = self.wake.clone() else {
            self.pending
                .push(spawn_expansion(&self.workspace, directory, is_refresh)?);
            return Ok(());
        };
        let tracked_dir = normalize_dir_path(&directory);
        let request = self.workspace.begin_expansion(&directory)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        let join = thread::Builder::new()
            .name("kode-explorer-expand".to_owned())
            .spawn(move || {
                if !worker_cancel.load(Ordering::Acquire) {
                    let prepared = request.prepare();
                    if !worker_cancel.load(Ordering::Acquire) {
                        let _ = sender.send(prepared);
                        wake.notify();
                    }
                }
            })
            .map_err(ExplorerError::ThreadSpawn)?;
        self.pending.push(PendingExpansion {
            directory: tracked_dir,
            receiver,
            cancel,
            cancelled: false,
            is_refresh,
            join,
        });
        Ok(())
    }

    /// Polls completed directory work, applies prepared rows, and refreshes quick-open memory.
    pub fn poll_updates(&mut self) -> Vec<Result<(), ExplorerError>> {
        let batch = drain_completed(&mut self.pending);
        let mut outcomes = Vec::with_capacity(batch.prepared.len());
        for result in batch.prepared {
            outcomes.push(result.and_then(|prepared| {
                let prepared_dir = prepared.directory().to_owned();
                if self.workspace.apply_prepared_if_current(prepared)? {
                    self.index_gen = self.index_gen.saturating_add(1);
                    if let Some(budget) = self.pending_chains.remove(&prepared_dir)
                        && let Some(next) = chain::expand_chain_with_budget(
                            &mut self.workspace, &mut self.pending_chains, &prepared_dir, budget,
                        )?
                    {
                        self.request_expand(next)?;
                    }
                    self.refresh_quick_open()?;
                    self.advance_pending_locate()
                } else { Ok(()) }
            }));
        }
        if (batch.advance_refresh || !self.pending_refresh.is_empty())
            && let Err(error) = self.dispatch_next_refresh()
        {
            outcomes.push(Err(error));
        }
        outcomes
    }

    /// Builds a stable visible row snapshot without touching the filesystem.
    ///
    /// Expansion is read directly from the [`WorkspaceTree`] virtual projection, which is
    /// now the single source of truth, so no ancestor re-filtering is required.
    #[must_use]
    pub fn snapshot(&self) -> ExplorerSnapshot {
        let mut rows: Vec<ExplorerRow> = self
            .workspace
            .virtual_tree()
            .visible()
            .iter()
            .filter_map(|flat| {
                let entry = self.workspace.entry_by_key(flat.key())?;
                let path = entry.path();
                Some(ExplorerRow {
                    key: flat.key(),
                    path: path.to_string(),
                    label: entry.label().to_string(),
                    depth: flat.depth(),
                    expanded: flat.is_expanded(),
                    // Directory-ness is authoritative from the workspace entry, not the
                    // virtual-tree projection: kpui recomputes `has_children` from the live
                    // child list, so a directory that just lost its last child would lose its
                    // chevron and stop toggling. `is_dir()` keeps empty folders expandable.
                    has_children: entry.is_dir(),
                    status: entry.status(),
                    badge: entry.badge_text(),
                    selected: self.selection.contains(path),
                    dirty_descendant: false,
                })
            })
            .collect();
        propagate_dirty_status(&mut rows);
        ExplorerSnapshot { rows }
    }

    /// Toggles one directory with sole-folder chain expansion and chain collapse.
    pub fn toggle_directory(&mut self, directory: &str) -> Result<bool, ExplorerError> {
        if !self.workspace.entry(directory).is_some_and(|entry| entry.is_dir()) {
            return Err(WorkspaceError::InvalidRelativePath(directory.to_string()).into());
        }
        if self.workspace.is_expanded(directory) {
            self.pending_chains.retain(|p, _| p != directory && !is_ancestor_or_self(directory, p));
            chain::collapse_chain_ancestors(&mut self.workspace, directory)?;
            self.index_gen = self.index_gen.saturating_add(1);
            return Ok(false);
        }
        let unloaded = chain::expand_chain(&mut self.workspace, &mut self.pending_chains, directory)?;
        self.index_gen = self.index_gen.saturating_add(1);
        if let Some(target) = unloaded {
            self.request_expand(target)?;
        }
        Ok(true)
    }

    /// Collapses every projected directory while retaining stable identities for restoration.
    pub fn collapse_all(&mut self) {
        self.pending_chains.clear();
        let ws = &mut self.workspace;
        let dirs: Vec<String> = ws.known_paths().into_iter()
            .filter(|p| !p.is_empty() && ws.entry(p).is_some_and(|e| e.is_dir())).collect();
        for dir in dirs {
            let _ = ws.collapse_dir(&dir);
        }
        self.index_gen = self.index_gen.saturating_add(1);
    }

    /// Reveals one path's ancestors progressively and selects it once loaded.
    pub fn locate(&mut self, path: &str) -> Result<(), ExplorerError> {
        let normalized = normalize_dir_path(path);
        let normalized = normalized.strip_prefix("./").unwrap_or(&normalized).to_owned();
        if self.workspace.entry(&normalized).is_some() {
            self.pending_locate = None;
            self.selection.select_single(Some(normalized.clone()));
            self.index_gen = self.index_gen.saturating_add(1);
            for dir in chain::load_ancestors(&mut self.workspace, &normalized)? {
                self.request_expand(dir)?;
            }
            return Ok(());
        }
        self.pending_locate = Some(normalized);
        self.advance_pending_locate()
    }

    /// Returns the currently selected workspace-relative path, if any.
    #[must_use]
    pub fn selected_path(&self) -> Option<&str> {
        self.selection.primary()
    }

    /// Sets or clears the current Explorer selection without touching the filesystem.
    #[allow(dead_code, reason = "Integration Owner wires Explorer keyboard nav into input.rs.")]
    pub fn select_path(&mut self, path: Option<String>) {
        self.selection.select_single(path);
        self.index_gen = self.index_gen.saturating_add(1);
    }

    /// Updates ignore traversal policy and refreshes directories strictly root-first.
    pub fn set_ignore_traversal(
        &mut self,
        traversal: IgnoreTraversal,
    ) -> Result<(), ExplorerError> {
        if !self.mounted {
            return Err(ExplorerError::Unmounted);
        }
        self.workspace.set_ignore_traversal(traversal);
        let prior_queued = self.pending_refresh.drain(..).collect::<Vec<_>>();
        self.pending_refresh =
            collect_refresh_targets(&self.workspace, &self.pending, prior_queued);
        for pending in &mut self.pending {
            pending.cancelled = true;
            pending.cancel.store(true, Ordering::Release);
        }
        self.dispatch_next_refresh()
    }

    /// Dispatches the next surviving directory in the topological refresh queue.
    fn dispatch_next_refresh(&mut self) -> Result<(), ExplorerError> {
        if self.pending.iter().any(|p| p.is_refresh && !p.cancelled) {
            return Ok(());
        }
        if let Some(next) = self.pending_refresh.front()
            && self
                .pending
                .iter()
                .any(|p| !p.cancelled && is_ancestor_or_self(&p.directory, next))
        {
            return Ok(());
        }
        while let Some(dir) = self.pending_refresh.pop_front() {
            if self.workspace.entry(&dir).is_some_and(|e| e.is_dir()) {
                return self.request_expand_internal(dir, true);
            }
        }
        Ok(())
    }

    /// Advances a pending locate request by expanding the next missing ancestor directory.
    fn advance_pending_locate(&mut self) -> Result<(), ExplorerError> {
        let Some(target) = self.pending_locate.clone() else {
            return Ok(());
        };
        if self.workspace.entry(&target).is_some() {
            self.pending_locate = None;
            self.selection.select_single(Some(target.clone()));
            self.index_gen = self.index_gen.saturating_add(1);
            for dir in chain::load_ancestors(&mut self.workspace, &target)? {
                self.request_expand(dir)?;
            }
            return Ok(());
        }
        if let Some(dir) = chain::next_unloaded_ancestor(&mut self.workspace, &target)? {
            if self.pending.iter().any(|p| !p.cancelled && p.directory == dir) {
                return Ok(());
            }
            return self.request_expand(dir);
        }
        self.pending_locate = None;
        Err(WorkspaceError::InvalidRelativePath(target).into())
    }

    /// Re-reads only directories already loaded by the current Explorer projection.
    pub fn refresh_loaded(&mut self) -> Result<(), ExplorerError> {
        let ws = &self.workspace;
        let dirs: Vec<_> = ws
            .known_paths()
            .into_iter()
            .filter(|p| ws.is_loaded(p) && ws.entry(p).is_some_and(|e| e.is_dir()))
            .collect();
        dirs.into_iter().try_for_each(|d| self.request_expand(d))
    }

    /// Returns ranked quick-open paths from the current in-memory workspace projection.
    #[must_use]
    pub fn quick_open(&self, query: &str) -> Vec<QuickOpenMatch> {
        self.quick_open.search(query)
    }

    /// Applies watcher events from the interactive host filesystem notification loop.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Forwarded from native host WorkspaceWatcher loop")
    )]
    pub fn apply_changes(&mut self, events: &[FsChangeEvent]) -> Result<(), ExplorerError> {
        if !self.mounted {
            return Err(ExplorerError::Unmounted);
        }
        self.workspace.apply_change_batch(events)?;
        self.record_watch_renames(events);
        self.index_gen = self.index_gen.saturating_add(1);
        self.refresh_quick_open()
    }

    /// Returns the monotonic index generation for `ExplorerProjectionCache` gating.
    #[must_use]
    pub const fn index_gen(&self) -> u64 {
        self.index_gen
    }

    /// Returns whether the controller is mounted.
    #[must_use]
    pub const fn is_mounted(&self) -> bool {
        self.mounted
    }

    /// Returns whether directory expansion or refresh work is still in flight.
    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || !self.pending_refresh.is_empty()
    }

    /// Cancels outstanding directory requests and clears controller-owned UI state.
    pub fn unmount(&mut self) {
        if !std::mem::replace(&mut self.mounted, false) {
            return;
        }
        let pending: Vec<_> = self.pending.drain(..).collect();
        for item in &pending {
            item.cancel.store(true, Ordering::Release);
        }
        // Join cancelled workers so none outlive the controller or race CRT teardown.
        for item in pending {
            let _ = item.join.join();
        }
        self.pending_refresh.clear();
        self.pending_chains.clear();
        self.quick_open = QuickOpenIndex::default();
        self.selection.clear();
        let _ = self.speed_search.clear();
        self.pending_locate = None;
    }

    /// Rebuilds the contiguous quick-open arena from paths already projected in memory.
    fn refresh_quick_open(&mut self) -> Result<(), ExplorerError> {
        let paths = self.workspace.known_paths();
        self.quick_open = QuickOpenIndex::new(paths.into_iter().filter(|p| !p.is_empty()))?;
        Ok(())
    }
}

impl Drop for ExplorerController {
    /// Releases pending expansion workers when the view model is dropped.
    fn drop(&mut self) {
        self.unmount();
    }
}

#[cfg(test)]
mod d7_acceptance_tests;
#[cfg(test)]
mod workspace_tests;
#[cfg(test)]
mod tests;
