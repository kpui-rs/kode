// @author kongweiguang

#![allow(
    unreachable_pub,
    reason = "WP-27 wires these app-private adapters into the window"
)]

//! Asynchronous explorer controller and immutable row snapshots for the Kode workbench.

use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};

use kode_core::workspace::{
    FsChangeEvent, GitFileStatus, PreparedDirectory, QuickOpenError, QuickOpenIndex,
    QuickOpenMatch, WorkspaceError, WorkspaceTree,
};
use kpui::types::RowKey;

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
}

/// Read-only explorer projection produced without filesystem access.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExplorerSnapshot {
    /// Visible preorder rows in the current tree projection.
    pub rows: Vec<ExplorerRow>,
}

/// Explorer lifecycle or asynchronous expansion failure.
#[derive(Debug)]
pub enum ExplorerError {
    /// An operation was requested after unmount.
    Unmounted,
    /// The directory worker could not be started.
    ThreadSpawn(io::Error),
    /// Workspace preparation or projection update failed.
    Workspace(WorkspaceError),
    /// Quick-open index rebuild exceeded its compact offset domain.
    QuickOpen(QuickOpenError),
    /// A directory worker panicked before returning its prepared result.
    WorkerPanicked,
}

impl std::fmt::Display for ExplorerError {
    /// Formats an explorer controller failure.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unmounted => f.write_str("explorer controller is unmounted"),
            Self::ThreadSpawn(error) => write!(f, "directory worker could not start: {error}"),
            Self::Workspace(error) => write!(f, "workspace projection failed: {error}"),
            Self::QuickOpen(error) => write!(f, "quick-open index rebuild failed: {error}"),
            Self::WorkerPanicked => f.write_str("directory worker panicked"),
        }
    }
}

impl std::error::Error for ExplorerError {}

impl From<WorkspaceError> for ExplorerError {
    /// Preserves the originating workspace error.
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}

impl From<QuickOpenError> for ExplorerError {
    /// Preserves the quick-open arena error.
    fn from(error: QuickOpenError) -> Self {
        Self::QuickOpen(error)
    }
}

struct PendingExpansion {
    receiver: Receiver<Result<PreparedDirectory, WorkspaceError>>,
    cancel: Arc<AtomicBool>,
    join: JoinHandle<()>,
}

/// Bridges lazy workspace projection and quick-open ranking to a UI-friendly view model.
pub struct ExplorerController {
    workspace: WorkspaceTree,
    quick_open: QuickOpenIndex,
    pending: Vec<PendingExpansion>,
    collapsed: BTreeSet<String>,
    selected: Option<String>,
    mounted: bool,
}

impl std::fmt::Debug for ExplorerController {
    /// Reports lifecycle state and outstanding directory work.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExplorerController")
            .field("mounted", &self.mounted)
            .field("pending_expansions", &self.pending.len())
            .field("collapsed", &self.collapsed)
            .field("selected", &self.selected)
            .field("workspace", &self.workspace)
            .finish_non_exhaustive()
    }
}

impl ExplorerController {
    /// Mounts a controller around an already-created root-only workspace projection.
    pub fn mount(workspace: WorkspaceTree) -> Result<Self, ExplorerError> {
        let quick_open = QuickOpenIndex::new(
            workspace
                .known_paths()
                .into_iter()
                .filter(|path| !path.is_empty()),
        )?;
        Ok(Self {
            workspace,
            quick_open,
            pending: Vec::new(),
            collapsed: BTreeSet::new(),
            selected: None,
            mounted: true,
        })
    }

    /// Queues one direct-directory read on a worker without blocking the UI thread.
    pub fn request_expand(&mut self, directory: impl Into<String>) -> Result<(), ExplorerError> {
        if !self.mounted {
            return Err(ExplorerError::Unmounted);
        }
        let context = self.workspace.io_context();
        let directory = directory.into();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        let join = thread::Builder::new()
            .name("kode-explorer-expand".to_owned())
            .spawn(move || {
                if worker_cancel.load(Ordering::Acquire) {
                    return;
                }
                let prepared = context.prepare_expansion(&directory);
                if !worker_cancel.load(Ordering::Acquire) {
                    let _ = sender.send(prepared);
                }
            })
            .map_err(ExplorerError::ThreadSpawn)?;
        self.pending.push(PendingExpansion {
            receiver,
            cancel,
            join,
        });
        Ok(())
    }

    /// Polls completed directory work, applies prepared rows, and refreshes quick-open memory.
    pub fn poll_updates(&mut self) -> Vec<Result<(), ExplorerError>> {
        let mut outcomes = Vec::new();
        let mut index = 0;
        while index < self.pending.len() {
            match self.pending[index].receiver.try_recv() {
                Ok(result) => {
                    let pending = self.pending.remove(index);
                    if pending.join.join().is_err() {
                        outcomes.push(Err(ExplorerError::WorkerPanicked));
                        continue;
                    }
                    outcomes.push(
                        result
                            .map_err(ExplorerError::Workspace)
                            .and_then(|prepared| {
                                self.workspace.apply_prepared(prepared)?;
                                self.refresh_quick_open()
                            }),
                    );
                }
                Err(TryRecvError::Disconnected) if self.pending[index].join.is_finished() => {
                    let pending = self.pending.remove(index);
                    let _ = pending.join.join();
                    outcomes.push(Err(ExplorerError::WorkerPanicked));
                }
                Err(TryRecvError::Disconnected | TryRecvError::Empty) => index += 1,
            }
        }
        outcomes
    }

    /// Builds a stable visible row snapshot without touching the filesystem.
    #[must_use]
    pub fn snapshot(&self) -> ExplorerSnapshot {
        let rows = self
            .workspace
            .virtual_tree()
            .visible()
            .iter()
            .filter_map(|flat| {
                let entry = self.workspace.entry_by_key(flat.key())?;
                let path = entry.path();
                if self.hidden_by_collapsed_ancestor(path) {
                    return None;
                }
                Some(ExplorerRow {
                    key: flat.key(),
                    path: path.to_string(),
                    label: entry.label().to_string(),
                    depth: flat.depth(),
                    expanded: entry.is_dir()
                        && self.workspace.is_loaded(path)
                        && !self.collapsed.contains(path),
                    has_children: flat.has_children(),
                    status: entry.status(),
                    badge: entry.badge_text(),
                    selected: self.selected.as_deref() == Some(path),
                })
            })
            .collect();
        ExplorerSnapshot { rows }
    }

    /// Toggles one directory, starting lazy I/O only when a collapsed directory first opens.
    pub fn toggle_directory(&mut self, directory: &str) -> Result<bool, ExplorerError> {
        let entry = self
            .workspace
            .entry(directory)
            .ok_or_else(|| WorkspaceError::InvalidRelativePath(directory.to_string()))?;
        if !entry.is_dir() {
            return Err(WorkspaceError::InvalidRelativePath(directory.to_string()).into());
        }
        let expanded = self.workspace.is_loaded(directory) && !self.collapsed.contains(directory);
        if expanded {
            self.collapsed.insert(directory.to_string());
            return Ok(false);
        }
        self.collapsed.remove(directory);
        if !self.workspace.is_loaded(directory) {
            self.request_expand(directory)?;
        }
        Ok(true)
    }

    /// Collapses every projected directory while retaining stable identities for restoration.
    pub fn collapse_all(&mut self) {
        self.collapsed = self
            .workspace
            .known_paths()
            .into_iter()
            .filter(|path| {
                !path.is_empty()
                    && self
                        .workspace
                        .entry(path)
                        .is_some_and(|entry| entry.is_dir())
            })
            .collect();
    }

    /// Reveals one path's ancestors and selects it without scanning unrelated directories.
    pub fn locate(&mut self, path: &str) -> Result<(), ExplorerError> {
        if self.workspace.entry(path).is_none() {
            return Err(WorkspaceError::InvalidRelativePath(path.to_string()).into());
        }
        self.selected = Some(path.to_string());
        let mut ancestor = path.to_string();
        while let Some((parent, _)) = ancestor.rsplit_once('/') {
            ancestor = parent.to_string();
            self.collapsed.remove(&ancestor);
            if !self.workspace.is_loaded(&ancestor) {
                self.request_expand(&ancestor)?;
            }
        }
        self.collapsed.remove("");
        if !self.workspace.is_loaded("") {
            self.request_expand("")?;
        }
        Ok(())
    }

    /// Re-reads only directories already loaded by the current Explorer projection.
    pub fn refresh_loaded(&mut self) -> Result<(), ExplorerError> {
        let directories: Vec<String> = self
            .workspace
            .known_paths()
            .into_iter()
            .filter(|path| {
                self.workspace.is_loaded(path)
                    && self
                        .workspace
                        .entry(path)
                        .is_some_and(|entry| entry.is_dir())
            })
            .collect();
        for directory in directories {
            self.request_expand(directory)?;
        }
        Ok(())
    }

    /// Returns whether a collapsed ancestor hides this path from the flat projection.
    fn hidden_by_collapsed_ancestor(&self, path: &str) -> bool {
        if path.is_empty() {
            return false;
        }
        if self.collapsed.contains("") {
            return true;
        }
        let mut ancestor = path;
        while let Some((parent, _)) = ancestor.rsplit_once('/') {
            if self.collapsed.contains(parent) {
                return true;
            }
            ancestor = parent;
        }
        false
    }

    /// Returns ranked quick-open paths from the current in-memory workspace projection.
    #[must_use]
    pub fn quick_open(&self, query: &str) -> Vec<QuickOpenMatch> {
        self.quick_open.search(query)
    }

    /// Applies watcher events once the interactive workbench host has a filesystem notification loop.
    #[allow(
        dead_code,
        reason = "The native host forwards filesystem watcher batches through this boundary."
    )]
    pub fn apply_changes(&mut self, events: &[FsChangeEvent]) -> Result<(), ExplorerError> {
        if !self.mounted {
            return Err(ExplorerError::Unmounted);
        }
        self.workspace.apply_change_batch(events)?;
        self.refresh_quick_open()
    }

    /// Returns whether the controller is mounted.
    #[must_use]
    pub const fn is_mounted(&self) -> bool {
        self.mounted
    }

    /// Cancels outstanding directory requests and clears controller-owned UI state.
    pub fn unmount(&mut self) {
        if !self.mounted {
            return;
        }
        self.mounted = false;
        for pending in self.pending.drain(..) {
            pending.cancel.store(true, Ordering::Release);
        }
        self.quick_open = QuickOpenIndex::default();
        self.collapsed.clear();
        self.selected = None;
    }

    /// Rebuilds the contiguous quick-open arena from paths already projected in memory.
    fn refresh_quick_open(&mut self) -> Result<(), ExplorerError> {
        self.quick_open = QuickOpenIndex::new(
            self.workspace
                .known_paths()
                .into_iter()
                .filter(|path| !path.is_empty()),
        )?;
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
mod tests {
    use super::ExplorerController;
    use kode_core::workspace::{FsEntry, WorkspaceFs, WorkspaceTree};
    use std::io;
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    #[derive(Debug)]
    struct MemoryFs;

    impl WorkspaceFs for MemoryFs {
        /// Returns two fixed root children for the adapter lifecycle fixture.
        fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
            if relative_dir.is_empty() {
                Ok(vec![
                    FsEntry::new("src", true, 0),
                    FsEntry::new("main.rs", false, 10),
                ])
            } else {
                Ok(Vec::new())
            }
        }

        /// Returns a missing-file response because this fixture only tests directory projection.
        fn read_file(&self, _relative_path: &str) -> io::Result<Vec<u8>> {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing file"))
        }
    }

    /// Mounts, polls one asynchronous expansion, emits a snapshot, then unmounts cleanly.
    #[test]
    fn explorer_mount_update_snapshot_and_unmount_lifecycle() {
        let workspace = WorkspaceTree::new("workspace", Arc::new(MemoryFs))
            .unwrap_or_else(|error| panic!("workspace could not mount: {error}"));
        let mut controller = ExplorerController::mount(workspace)
            .unwrap_or_else(|error| panic!("explorer could not mount: {error}"));
        assert_eq!(controller.snapshot().rows.len(), 1);
        controller
            .request_expand("")
            .unwrap_or_else(|error| panic!("root expansion was not queued: {error}"));
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && controller.snapshot().rows.len() == 1 {
            let outcomes = controller.poll_updates();
            assert!(outcomes.iter().all(Result::is_ok));
            thread::yield_now();
        }
        let snapshot = controller.snapshot();
        assert_eq!(snapshot.rows.len(), 3);
        assert_eq!(
            controller
                .quick_open("main")
                .first()
                .map(|item| item.path.as_str()),
            Some("main.rs")
        );
        controller.unmount();
        assert!(!controller.is_mounted());
        assert!(controller.request_expand("").is_err());
    }
}
