// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking Git snapshot, active-file diff, and verified-commit worker plumbing for `GitPanel`.
//!
//! All subprocess execution happens on dedicated worker threads. Results are delivered through
//! `mpsc` receivers and applied on the UI thread with strict `(repo_root, ticket, revision)`
//! fencing so stale project/file results are dropped instead of corrupting live state.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;

use kode_buffer::{DocumentRevision, TextBuffer};
use kode_git::{
    BranchList, ChangeTreeEntry, CommitPreflightSnapshot, FolderStateSummary, GitCliRepo,
    GitDiffSnapshot, RepoOpState, SharedGitService, SideBySideView, aggregate_folder_states,
    build_change_entries, detect_repo_op_state, list_branches,
};
use kpui::types::DocPx;

use super::{
    GitPanel, GitRefreshTicket, MAX_GIT_DIFF_BYTES, MAX_GIT_DIFF_LINE_BYTES,
    find_oversized_line_len, git_err, porcelain,
};
use crate::workbench_app::i18n::tr;

/// Completed background verified-commit payload returned to the UI reducer.
pub(crate) struct CommitJobOutcome {
    pub(crate) message: String,
    pub(crate) result: Result<CommitJobResult, String>,
}

/// UI-thread-safe mirror of `CommitExecution` carrying only owned primitive data.
pub(crate) enum CommitJobResult {
    Committed {
        oid: String,
        pushed: bool,
    },
    HookModified {
        oid: String,
        warning: String,
    },
    CommittedPushPending {
        oid: String,
        remote: String,
        branch: String,
        reason: String,
        rejected: bool,
    },
}

/// Revision-fenced result of one background active-file worktree diff computation.
#[derive(Debug)]
pub(crate) struct AsyncDiffResult {
    repo_root: PathBuf,
    ticket: u64,
    revision: DocumentRevision,
    snapshot: GitDiffSnapshot,
    rows: u64,
}

/// Retained, clonable UI wake callback so a single-flight rerun can repaint without losing it.
#[derive(Clone)]
pub(crate) struct WakeCallback(Arc<dyn Fn() + Send + Sync>);

impl std::fmt::Debug for WakeCallback {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("WakeCallback")
    }
}

impl WakeCallback {
    /// Wraps any `Send + Sync` wake closure.
    fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    /// Returns a no-op wake used only when no previous callback is available.
    fn noop() -> Self {
        Self(Arc::new(|| {}))
    }

    /// Executes the underlying wake notification.
    pub(crate) fn call(&self) {
        (self.0)();
    }
}

/// Cohesive commit-panel metadata captured from one stable index window.
///
/// Produced both synchronously (`refresh_commit_metadata`) and on the background snapshot worker
/// so status, branch, and commit projections always publish together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommitMetadata {
    pub(crate) entries: Vec<ChangeTreeEntry>,
    pub(crate) summaries: BTreeMap<String, FolderStateSummary>,
    pub(crate) preflight: Option<CommitPreflightSnapshot>,
    pub(crate) branches: BranchList,
    pub(crate) repo_op_state: RepoOpState,
    pub(crate) branch_label: Option<String>,
}

impl Default for CommitMetadata {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            summaries: BTreeMap::new(),
            preflight: None,
            branches: BranchList::default(),
            repo_op_state: RepoOpState::Normal,
            branch_label: None,
        }
    }
}

impl GitPanel {
    /// Submits a single-flight non-blocking background Git snapshot tagged with `ticket`.
    ///
    /// The `on_done` wake callback is retained so that a coalesced rerun fired later from
    /// `poll_async_refresh` still repaints the UI (fixes the dropped empty-callback bug).
    pub(crate) fn request_async_refresh(
        &mut self,
        on_done: impl Fn() + Send + Sync + 'static,
    ) -> GitRefreshTicket {
        let wake = WakeCallback::new(on_done);
        self.pending_wake = Some(wake.clone());
        self.start_async_snapshot(wake)
    }

    /// Claims the single-flight slot and spawns one worker snapshot with `wake`.
    fn start_async_snapshot(&mut self, wake: WakeCallback) -> GitRefreshTicket {
        if let Some(svc) = self.service.as_deref()
            && svc.begin_status_read().is_none()
        {
            return GitRefreshTicket(self.latest_ticket);
        }
        self.latest_ticket = self.latest_ticket.saturating_add(1);
        let ticket = GitRefreshTicket(self.latest_ticket);
        self.updating = true;
        if self.repo.is_some() {
            self.reap_finished_workers();
            if let Some((rx, join)) = porcelain::spawn_async_snapshot(
                self.repo_root_dir().to_path_buf(),
                self.service.clone(),
                ticket,
                Arc::clone(&self.worker_cancel),
                wake,
            ) {
                self.pending_status = Some(rx);
                self.worker_joins.push(join);
            } else {
                self.pending_status = None;
            }
            if self.pending_status.is_none()
                && let Some(svc) = self.service.as_deref()
            {
                let _ = svc.finish_status_read();
                self.updating = false;
            }
        } else if let Some(svc) = self.service.as_deref() {
            let _ = svc.finish_status_read();
            self.updating = false;
        }
        ticket
    }

    /// Non-blockingly polls any completed background Git snapshot AND active-file diff, dropping
    /// stale results and honouring a coalesced single rerun.
    pub(crate) fn poll_async_refresh(&mut self) -> bool {
        let mut updated = false;
        let mut finished = false;
        if let Some(rx) = self.pending_status.take() {
            match rx.try_recv() {
                Ok(result) => {
                    finished = true;
                    self.updating = false;
                    match result {
                        Ok(snapshot)
                            if snapshot.ticket.0 == self.latest_ticket
                                && snapshot.repo_root.as_path() == self.repo_root_dir() =>
                        {
                            self.branch = snapshot.branch;
                            self.changed_files = snapshot.changed_files;
                            self.apply_commit_metadata(snapshot.metadata);
                            self.git_gen = self.git_gen.saturating_add(1);
                            updated = true;
                        }
                        Err((ticket, warning)) if ticket.0 == self.latest_ticket => {
                            self.last_warning = Some(warning);
                        }
                        // Stale ticket or previous project's root: discard cleanly.
                        _ => {}
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.pending_status = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    finished = true;
                    self.updating = false;
                }
            }
        }
        if finished {
            let rerun = self
                .service
                .as_deref()
                .is_some_and(SharedGitService::finish_status_read);
            if rerun {
                let wake = self.pending_wake.clone().unwrap_or_else(WakeCallback::noop);
                let _ = self.start_async_snapshot(wake);
                updated = true;
            }
        }
        let diff_updated = self.poll_async_diff();
        updated || diff_updated
    }

    /// Returns whether a background Git snapshot is currently in flight ("updating" marker).
    #[must_use]
    pub(crate) const fn is_updating(&self) -> bool {
        self.updating
    }

    /// Retargets `GitPanel` cleanly to another discovered repository without blocking the UI thread.
    pub(crate) fn set_repo_root_and_service(
        &mut self,
        root: PathBuf,
        repo: Option<GitCliRepo>,
        service: Option<Arc<SharedGitService>>,
        branch_hint: Option<&str>,
    ) {
        self.root = root;
        self.service = service;
        self.repo = repo;
        self.changed_files.clear();
        self.commit_entries = Arc::from(Vec::new());
        self.folder_summaries = Arc::new(BTreeMap::new());
        self.reviewed_preflight = None;
        self.branches = Arc::new(BranchList::default());
        self.repo_op_state = RepoOpState::Normal;
        self.diff = None;
        self.diff_rows = 0;
        self.last_warning = None;
        self.branch = branch_hint.unwrap_or("").to_owned();
        self.git_gen = self.git_gen.saturating_add(1);
    }

    /// Populates a subprocess-free `.git/HEAD` branch hint before the first full snapshot lands.
    pub(crate) fn set_branch_hint_if_empty(&mut self, hint: &str) {
        if self.branch.trim().is_empty() && !hint.trim().is_empty() {
            self.branch = hint.to_owned();
        }
    }

    /// Updates the displayed branch label immediately after a verified checkout and bumps `git_gen`.
    pub(crate) fn set_active_branch_label(&mut self, label: &str) {
        let trimmed = label.trim();
        if !trimmed.is_empty() && self.branch != trimmed {
            self.branch = trimmed.to_owned();
            self.git_gen = self.git_gen.saturating_add(1);
        }
    }

    /// Installs a background verified-commit job result channel.
    pub(crate) fn install_commit_job(&mut self, rx: Receiver<CommitJobOutcome>) {
        self.pending_commit = Some(rx);
    }

    /// Non-blockingly returns a completed background commit outcome, if any.
    pub(crate) fn poll_commit_job(&mut self) -> Option<CommitJobOutcome> {
        let rx = self.pending_commit.take()?;
        match rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.pending_commit = Some(rx);
                None
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        }
    }

    /// Returns whether a background commit is still running.
    #[must_use]
    pub(crate) const fn is_committing(&self) -> bool {
        self.pending_commit.is_some()
    }

    /// Schedules a non-blocking active-file worktree diff bound to `buffer`'s revision.
    ///
    /// Oversized buffers/lines are rejected synchronously via cheap bounds checks so callers keep
    /// an immediate actionable warning, while the actual `git diff` runs on a worker thread.
    pub(crate) fn request_async_diff(
        &mut self,
        relative_path: &str,
        buffer: &TextBuffer,
    ) -> Result<(), String> {
        if self.repo.is_none() {
            self.diff = None;
            self.diff_rows = 0;
            return Err(tr("git-repo-unavailable"));
        }
        let doc_len = buffer.len();
        if doc_len > MAX_GIT_DIFF_BYTES {
            self.diff = None;
            self.diff_rows = 0;
            return Err(format!(
                "Git diff deferred for large file ({doc_len} bytes exceeds {MAX_GIT_DIFF_BYTES} byte limit)"
            ));
        }
        if let Some(oversized) = find_oversized_line_len(buffer, doc_len, MAX_GIT_DIFF_LINE_BYTES)?
        {
            self.diff = None;
            self.diff_rows = 0;
            return Err(format!(
                "Git diff deferred for oversized line ({oversized} bytes exceeds {MAX_GIT_DIFF_LINE_BYTES} byte limit)"
            ));
        }
        let text = buffer
            .read_text()
            .map_err(|e| git_err("git-err-diff-read", e))?;
        let revision = buffer.revision();
        let root = self.repo_root_dir().to_path_buf();
        self.diff_ticket = self.diff_ticket.saturating_add(1);
        let ticket = self.diff_ticket;
        self.active_diff_revision = Some(revision);
        self.reap_finished_workers();
        if let Some((rx, join)) = spawn_async_diff(
            root,
            relative_path.to_owned(),
            text,
            revision,
            ticket,
            Arc::clone(&self.worker_cancel),
        ) {
            self.pending_diff = Some(rx);
            self.worker_joins.push(join);
        } else {
            self.pending_diff = None;
        }
        Ok(())
    }

    /// Non-blockingly applies a completed active-file diff when its revision/ticket still match.
    fn poll_async_diff(&mut self) -> bool {
        let Some(rx) = self.pending_diff.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(result))
                if result.ticket == self.diff_ticket
                    && result.repo_root.as_path() == self.repo_root_dir()
                    && Some(result.revision) == self.active_diff_revision =>
            {
                self.diff = Some(result.snapshot);
                self.diff_rows = result.rows;
                true
            }
            Ok(_) => false,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.pending_diff = Some(rx);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        }
    }

    /// A8: drops every in-flight Git read for the current project and fences stale results.
    ///
    /// Called when the project is switched or closed so a worker that finishes after the switch
    /// cannot publish a snapshot for the old worktree. Bumping both tickets invalidates any result
    /// still in transit, and releasing the single-flight status slot lets the next project start
    /// cleanly instead of inheriting an in-flight guard.
    pub(crate) fn cancel_in_flight(&mut self) {
        let had_status = self.pending_status.is_some() || self.updating;
        self.pending_status = None;
        self.pending_wake = None;
        self.updating = false;
        self.pending_diff = None;
        self.active_diff_revision = None;
        self.pending_commit = None;
        self.latest_ticket = self.latest_ticket.saturating_add(1);
        self.diff_ticket = self.diff_ticket.saturating_add(1);
        if had_status && let Some(service) = self.service.as_deref() {
            let _ = service.finish_status_read();
        }
    }

    /// Returns whether a background Git snapshot or diff is still in flight.
    #[cfg(test)]
    pub(crate) fn has_in_flight_git(&self) -> bool {
        self.updating || self.pending_status.is_some() || self.pending_diff.is_some()
    }

    /// Publishes one combined refresh notice, clearing it after complete success.
    pub(crate) fn finish_refresh(&mut self, warnings: Vec<String>) {
        self.last_warning = (!warnings.is_empty()).then(|| warnings.join("; "));
    }

    /// Returns the latest non-fatal refresh notice for status and diagnostics.
    pub(crate) fn last_warning(&self) -> Option<&str> {
        self.last_warning.as_deref()
    }

    /// Reaps finished background worker handles without blocking the UI thread.
    pub(super) fn reap_finished_workers(&mut self) {
        let mut remaining = Vec::with_capacity(self.worker_joins.len());
        for join in self.worker_joins.drain(..) {
            if join.is_finished() { let _ = join.join(); } else { remaining.push(join); }
        }
        self.worker_joins = remaining;
    }

    /// Cancels and joins all active Git snapshot and diff workers before process exit.
    pub(crate) fn shutdown_for_exit(&mut self) {
        self.worker_cancel.store(true, Ordering::Release);
        self.pending_wake = None;
        self.pending_status = None;
        self.pending_diff = None;
        for join in self.worker_joins.drain(..) { let _ = join.join(); }
    }
}

impl Drop for GitPanel {
    fn drop(&mut self) {
        self.shutdown_for_exit();
    }
}

/// Captures status entries, folder summaries, preflight, branches, and op state from a repo.
///
/// Shared by the synchronous `refresh_commit_metadata` and the background snapshot worker so both
/// paths publish an identical cohesive projection.
pub(crate) fn capture_commit_metadata(repo: &GitCliRepo) -> CommitMetadata {
    let mut metadata = CommitMetadata::default();
    // Publish commit entries, folder summaries, and preflight atomically from one validated capture.
    match CommitPreflightSnapshot::capture_reviewed(repo) {
        Ok((entries, preflight)) => {
            metadata.branch_label = super::branch_label_from_preflight(&preflight);
            metadata.summaries = aggregate_folder_states(&entries);
            metadata.entries = entries;
            metadata.preflight = Some(preflight);
        }
        Err(_) => {
            // Clear on failure (unmerged conflicts or unstable index) so stale snapshots cannot commit.
            if let Ok(snapshot) = repo.status() {
                let entries = build_change_entries(snapshot.entries());
                metadata.summaries = aggregate_folder_states(&entries);
                metadata.entries = entries;
                metadata.branch_label = super::branch_label_from_head(snapshot.branch().head());
            }
        }
    }
    if let Ok(list) = list_branches(repo) {
        metadata.branches = list;
    }
    metadata.repo_op_state = detect_repo_op_state(repo);
    metadata
}

type AsyncDiffWorker = (Receiver<Result<AsyncDiffResult, (u64, String)>>, JoinHandle<()>);

/// Spawns a worker that computes one worktree diff and its virtual row count off the UI thread.
fn spawn_async_diff(
    root: PathBuf,
    relative_path: String,
    text: String,
    revision: DocumentRevision,
    ticket: u64,
    cancel: Arc<AtomicBool>,
) -> Option<AsyncDiffWorker> {
    let (tx, rx) = std::sync::mpsc::channel();
    let join = std::thread::Builder::new().name("kode-git-diff".to_owned()).spawn(move || {
        if cancel.load(Ordering::Acquire) { return; }
        let result = (|| -> Result<AsyncDiffResult, String> {
            let repo = GitCliRepo::open(&root).map_err(|err| format!("Git repository open failed: {err}"))?;
            let snapshot = repo.diff_worktree(&relative_path, &text, revision)
                .map_err(|err| format!("Git worktree diff failed: {err}"))?;
            let view = SideBySideView::new(snapshot.snapshot(), DocPx(f64::from(crate::theme::metrics::CODE_LINE_HEIGHT)))
                .map_err(|err| format!("Git diff side-by-side failed: {err:?}"))?;
            Ok(AsyncDiffResult { repo_root: root, ticket, revision, rows: view.virtual_index().row_count(), snapshot })
        })();
        if cancel.load(Ordering::Acquire) { return; }
        let _ = tx.send(result.map_err(|err| (ticket, err)));
    }).ok()?;
    Some((rx, join))
}
