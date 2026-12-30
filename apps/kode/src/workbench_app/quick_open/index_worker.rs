// @author kongweiguang
#![deny(unsafe_code)]

//! Off-UI background workspace file index coordinator with cancellation and generation fencing.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use kode_core::workspace::GitignoreMatcher;
use kode_core::{MAX_INDEX_FILES, WorkspaceFileIndex};

/// Host wake callback fired after a non-stale background scan finishes.
pub(crate) type WakeCallback = Arc<dyn Fn() + Send + Sync + 'static>;

/// Lifecycle status of the background file index coordinator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum IndexWorkerState {
    #[default]
    Idle,
    Scanning,
    Ready,
    Failed,
}

/// Result payload delivered from a background scan thread to the UI coordinator.
struct IndexScanMessage {
    scan_id: u64,
    workspace_gen: u64,
    outcome: Result<WorkspaceFileIndex, String>,
}

/// Bounded wait for a cancelled scan thread on `Drop` or explicit shutdown.
const DROP_JOIN_TIMEOUT: Duration = Duration::from_secs(2);
/// Generous bounded wait before process exit so no scan thread races CRT teardown.
const EXIT_JOIN_TIMEOUT: Duration = Duration::from_secs(5);

struct ScanWorkerHandle {
    join: JoinHandle<()>,
    done_rx: Receiver<()>,
}

impl ScanWorkerHandle {
    fn is_finished(&self) -> bool {
        self.join.is_finished()
    }

    fn join_bounded(self, timeout: Duration) {
        let finished = match self.done_rx.recv_timeout(timeout) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
        };
        if finished {
            let _ = self.join.join();
        }
    }
}

struct ScanDoneGuard(Option<Sender<()>>);

impl Drop for ScanDoneGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

/// Owns the active `WorkspaceFileIndex` snapshot and one cancellable background scan thread.
pub(crate) struct FileIndexCoordinator {
    root: Option<PathBuf>,
    snapshot: Arc<WorkspaceFileIndex>,
    state: IndexWorkerState,
    last_error: Option<String>,
    workspace_gen: u64,
    current_scan_id: u64,
    active_gen: Arc<AtomicU64>,
    cancel_flag: Arc<AtomicBool>,
    receiver: Option<Receiver<IndexScanMessage>>,
    wake: Option<WakeCallback>,
    active_worker: Option<ScanWorkerHandle>,
    retired_workers: Vec<ScanWorkerHandle>,
}

impl fmt::Debug for FileIndexCoordinator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileIndexCoordinator")
            .field("root", &self.root)
            .field("file_count", &self.snapshot.file_count())
            .field("truncated", &self.snapshot.is_truncated())
            .field("state", &self.state)
            .field("workspace_gen", &self.workspace_gen)
            .field("current_scan_id", &self.current_scan_id)
            .field("has_error", &self.last_error.is_some())
            .finish()
    }
}

impl Default for FileIndexCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FileIndexCoordinator {
    fn drop(&mut self) {
        self.shutdown_with_timeout(DROP_JOIN_TIMEOUT);
    }
}

#[allow(
    dead_code,
    reason = "Inspection accessors retained for tests and status UI"
)]
impl FileIndexCoordinator {
    /// Creates an idle coordinator with an empty `WorkspaceFileIndex` snapshot.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            root: None,
            snapshot: Arc::new(WorkspaceFileIndex::default()),
            state: IndexWorkerState::Idle,
            last_error: None,
            workspace_gen: 0,
            current_scan_id: 0,
            active_gen: Arc::new(AtomicU64::new(0)),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            receiver: None,
            wake: None,
            active_worker: None,
            retired_workers: Vec::new(),
        }
    }

    /// Registers a wake hook invoked when a current-generation scan completes.
    pub(crate) fn set_wake_callback(&mut self, callback: WakeCallback) {
        self.wake = Some(callback);
    }

    /// Returns the latest committed generation-tagged file index snapshot.
    #[must_use]
    pub(crate) fn snapshot(&self) -> Arc<WorkspaceFileIndex> {
        Arc::clone(&self.snapshot)
    }

    /// Returns the current lifecycle state of the coordinator.
    #[must_use]
    pub(crate) const fn state(&self) -> IndexWorkerState {
        self.state
    }

    /// Returns the active workspace generation fence.
    #[must_use]
    pub(crate) const fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    /// Returns the latest scan error message, if the most recent scan failed.
    #[must_use]
    pub(crate) fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Cancels any in-flight scan and advances the generation fence.
    pub(crate) fn cancel(&mut self) {
        self.cancel_flag.store(true, Ordering::Release);
        self.current_scan_id = self.current_scan_id.wrapping_add(1);
        self.receiver = None;
        if let Some(worker) = self.active_worker.take() {
            self.retired_workers.push(worker);
        }
        self.reap_finished_workers();
        if self.state == IndexWorkerState::Scanning {
            self.state = IndexWorkerState::Idle;
        }
    }

    /// Cancels and joins all active and retired scan threads before process exit.
    pub(crate) fn shutdown_for_exit(&mut self) {
        self.shutdown_with_timeout(EXIT_JOIN_TIMEOUT);
    }

    fn shutdown_with_timeout(&mut self, timeout: Duration) {
        self.cancel_flag.store(true, Ordering::Release);
        self.current_scan_id = self.current_scan_id.wrapping_add(1);
        self.receiver = None;
        self.wake = None;
        if let Some(worker) = self.active_worker.take() {
            self.retired_workers.push(worker);
        }
        for worker in self.retired_workers.drain(..) {
            worker.join_bounded(timeout);
        }
        if self.state == IndexWorkerState::Scanning {
            self.state = IndexWorkerState::Idle;
        }
    }

    fn reap_finished_workers(&mut self) {
        let mut remaining = Vec::with_capacity(self.retired_workers.len());
        for worker in self.retired_workers.drain(..) {
            if worker.is_finished() {
                let _ = worker.join.join();
            } else {
                remaining.push(worker);
            }
        }
        self.retired_workers = remaining;
    }

    /// Starts an off-UI workspace scan fenced to `workspace_gen`.
    ///
    /// Switching workspaces cancels the previous scan immediately so stale paths are never
    /// committed into the new workspace snapshot.
    pub(crate) fn start_scan(&mut self, root: PathBuf, workspace_gen: u64) {
        self.cancel_flag.store(true, Ordering::Release);
        if let Some(worker) = self.active_worker.take() {
            self.retired_workers.push(worker);
        }
        self.reap_finished_workers();
        if self.workspace_gen != workspace_gen || self.root.as_ref() != Some(&root) {
            self.snapshot = Arc::new(WorkspaceFileIndex::from_paths(Vec::new(), workspace_gen));
        }
        self.root = Some(root.clone());
        self.workspace_gen = workspace_gen;
        self.current_scan_id = self.current_scan_id.wrapping_add(1);
        let scan_id = self.current_scan_id;
        self.active_gen.store(workspace_gen, Ordering::Release);
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.cancel_flag = Arc::clone(&cancel_flag);
        self.state = IndexWorkerState::Scanning;
        self.last_error = None;

        let (sender, receiver) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        self.receiver = Some(receiver);
        let active_gen = Arc::clone(&self.active_gen);
        let wake = self.wake.clone();

        let spawn_result = thread::Builder::new()
            .name("kode-file-index".to_owned())
            .spawn(move || {
                let _done_guard = ScanDoneGuard(Some(done_tx));
                let outcome = scan_workspace_index(&root, workspace_gen, &cancel_flag, &active_gen);
                let still_current = !cancel_flag.load(Ordering::Acquire)
                    && active_gen.load(Ordering::Acquire) == workspace_gen;
                if !still_current {
                    return;
                }
                let _ = sender.send(IndexScanMessage {
                    scan_id,
                    workspace_gen,
                    outcome,
                });
                if let Some(callback) = wake {
                    callback();
                }
            });

        match spawn_result {
            Ok(join) => {
                self.active_worker = Some(ScanWorkerHandle { join, done_rx });
            }
            Err(error) => {
                self.receiver = None;
                self.state = IndexWorkerState::Failed;
                let err_str = error.to_string();
                self.last_error = Some(crate::workbench_app::i18n::tr_args(
                    "explorer-index-spawn-failed",
                    &[("err", kode_core::i18n::ArgValue::Str(&err_str))],
                ));
            }
        }
    }

    /// Invalidates the current index snapshot and schedules a rescan when a root is known.
    ///
    /// Intended for filesystem watcher notifications and Explorer create/delete/rename hooks.
    pub(crate) fn invalidate(&mut self) {
        if let Some(root) = self.root.clone() {
            self.start_scan(root, self.workspace_gen);
        } else {
            self.cancel();
            self.snapshot = Arc::new(WorkspaceFileIndex::from_paths(
                Vec::new(),
                self.workspace_gen,
            ));
            self.state = IndexWorkerState::Idle;
        }
    }

    /// Polls for completed background scans without blocking the UI thread.
    ///
    /// Strictly discards any message whose `scan_id` or `workspace_gen` does not match the
    /// active fence. Returns `Some(snapshot)` only when a new current snapshot is committed.
    pub(crate) fn poll(&mut self) -> Option<Arc<WorkspaceFileIndex>> {
        let mut messages = Vec::new();
        let mut disconnected = false;
        if let Some(receiver) = self.receiver.as_ref() {
            loop {
                match receiver.try_recv() {
                    Ok(message) => messages.push(message),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        let mut committed = None;
        for message in messages {
            if let Some(snapshot) = self.accept_message(message) {
                committed = Some(snapshot);
            }
        }
        if disconnected || committed.is_some() {
            self.receiver = None;
            if disconnected && self.state == IndexWorkerState::Scanning {
                self.state = IndexWorkerState::Idle;
            }
        }
        committed
    }

    /// Commits `message` only when both `scan_id` and `workspace_gen` match active fences.
    fn accept_message(&mut self, message: IndexScanMessage) -> Option<Arc<WorkspaceFileIndex>> {
        if message.scan_id != self.current_scan_id
            || message.workspace_gen != self.workspace_gen
            || self.cancel_flag.load(Ordering::Acquire)
        {
            return None;
        }
        match message.outcome {
            Ok(index) => {
                let arc = Arc::new(index);
                self.snapshot = Arc::clone(&arc);
                self.state = IndexWorkerState::Ready;
                self.last_error = None;
                Some(arc)
            }
            Err(error) => {
                self.state = IndexWorkerState::Failed;
                self.last_error = Some(error);
                None
            }
        }
    }

    /// Installs a prebuilt snapshot directly when it matches the active generation.
    #[cfg(test)]
    pub(crate) fn try_commit_snapshot_for_test(&mut self, index: WorkspaceFileIndex) -> bool {
        let message = IndexScanMessage {
            scan_id: self.current_scan_id,
            workspace_gen: index.workspace_gen(),
            outcome: Ok(index),
        };
        self.accept_message(message).is_some()
    }
}

/// Walks `root` using [`GitignoreMatcher`] while honoring cancellation and `MAX_INDEX_FILES`.
pub(crate) fn scan_workspace_index(
    root: &Path,
    workspace_gen: u64,
    cancel_flag: &AtomicBool,
    active_gen: &AtomicU64,
) -> Result<WorkspaceFileIndex, String> {
    if !root.is_dir() {
        let path_str = root.display().to_string();
        return Err(crate::workbench_app::i18n::tr_args(
            "explorer-index-root-missing",
            &[("path", kode_core::i18n::ArgValue::Str(&path_str))],
        ));
    }
    let mut matcher = GitignoreMatcher::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    let mut paths = Vec::new();

    while let Some((dir_path, rel_dir)) = stack.pop() {
        if is_aborted(cancel_flag, active_gen, workspace_gen) {
            return Ok(WorkspaceFileIndex::from_paths(Vec::new(), workspace_gen));
        }
        load_local_gitignore(&dir_path, &rel_dir, &mut matcher);

        let Ok(entries) = fs::read_dir(&dir_path) else {
            continue;
        };
        for entry in entries.flatten() {
            if is_aborted(cancel_flag, active_gen, workspace_gen) {
                return Ok(WorkspaceFileIndex::from_paths(Vec::new(), workspace_gen));
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if name == ".git" {
                continue;
            }
            let rel_path = if rel_dir.is_empty() {
                name.to_owned()
            } else {
                format!("{rel_dir}/{name}")
            };
            let is_dir = file_type.is_dir();
            if matcher.is_ignored(&rel_path, is_dir) {
                continue;
            }
            if is_dir {
                stack.push((entry.path(), rel_path));
            } else if file_type.is_file() {
                if paths.len() >= MAX_INDEX_FILES {
                    // Push one sentinel past the cap so `from_paths` records `is_truncated()`.
                    paths.push(rel_path);
                    return Ok(WorkspaceFileIndex::from_paths(paths, workspace_gen));
                }
                paths.push(rel_path);
            }
        }
    }

    Ok(WorkspaceFileIndex::from_paths(paths, workspace_gen))
}

/// Checks whether the scan has been cancelled or superseded by a newer workspace generation.
fn is_aborted(cancel_flag: &AtomicBool, active_gen: &AtomicU64, workspace_gen: u64) -> bool {
    cancel_flag.load(Ordering::Acquire) || active_gen.load(Ordering::Acquire) != workspace_gen
}

/// Loads a directory's `.gitignore` rules into `matcher` when readable UTF-8 exists.
fn load_local_gitignore(dir_path: &Path, rel_dir: &str, matcher: &mut GitignoreMatcher) {
    let gitignore_path = dir_path.join(".gitignore");
    if let Ok(contents) = fs::read_to_string(gitignore_path) {
        let _ = matcher.add_file(rel_dir, &contents);
    }
}
