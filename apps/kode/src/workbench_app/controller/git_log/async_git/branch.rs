// @author kongweiguang

//! Tracked background branch operations: single active operation, stages, and results.

mod worker;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use kode_git::CancelToken;

use super::{AsyncGitEvent, AsyncGitPollResult, InitialLoadPayload};
use crate::workbench_app::controller::git_commit::branch_ops::types::{
    BranchOpKind, BranchOpRequest, BranchOpResult, BranchOpResultRecord, BranchOpSnapshot,
    BranchOpStage,
};
use crate::workbench_app::controller::git_log::GitLogController;
use crate::workbench_app::i18n::tr;

const HEAD_FINGERPRINT_POLL_INTERVAL: Duration = Duration::from_millis(500);
type HeadFingerprint = (Vec<u8>, Option<(u64, Option<SystemTime>)>);

/// Active worker-backed branch operation with its cancellation token.
#[derive(Debug)]
pub(crate) struct ActiveBranchOp {
    id: u64,
    repo_root: PathBuf,
    kind: BranchOpKind,
    target: String,
    initial_stage: BranchOpStage,
    stage: BranchOpStage,
    cancellable: bool,
    cancel: CancelToken,
}

/// Tracked passive list refresh that does not block mutating branch operations.
#[derive(Debug, Clone)]
pub(crate) struct ListOpRecord {
    id: u64,
    repo_root: PathBuf,
    target: String,
    initial_stage: BranchOpStage,
}

/// All tracked branch-operation state stored inside `AsyncGitState`.
#[derive(Debug, Default)]
pub(crate) struct BranchOpState {
    next_id: u64,
    active: Option<ActiveBranchOp>,
    list_active: Option<ListOpRecord>,
    results: VecDeque<BranchOpResultRecord>,
    last: Option<BranchOpResultRecord>,
    commit_succeeded: bool,
    observed_branch: Option<String>,
    pending_branch_label: Option<String>,
    last_fingerprint_check: Option<Instant>,
    external_refresh_in_flight: bool,
    head_fingerprint: Option<HeadFingerprint>,
}

impl BranchOpState {
    fn allocate_id(&mut self) -> u64 {
        self.next_id = self.next_id.saturating_add(1).max(1);
        self.next_id
    }

    #[cfg(test)]
    pub(crate) const fn has_active_operation(&self) -> bool {
        self.active.is_some()
    }

    /// Cancels and drops in-flight tracking when the project changes.
    pub(crate) fn fence(&mut self) {
        if let Some(active) = self.active.take() {
            active.cancel.cancel();
        }
        self.list_active = None;
        self.results.clear();
        self.last = None;
        self.observed_branch = None;
        self.pending_branch_label = None;
        self.last_fingerprint_check = None;
        self.external_refresh_in_flight = false;
        self.head_fingerprint = None;
    }
}

impl GitLogController {
    /// Starts one tracked background branch operation; returns its stable operation ID.
    pub(crate) fn start_branch_request(
        &mut self,
        repo_root: PathBuf,
        request: BranchOpRequest,
    ) -> Result<u64, String> {
        if self.async_git.branch.active.is_some() {
            return Err("branch operation already in progress".to_owned());
        }
        let op_id = self.async_git.branch.allocate_id();
        let kind = request.kind();
        let target = request.target_label();
        let cancel = CancelToken::default();
        self.async_git.branch.active = Some(ActiveBranchOp {
            id: op_id,
            repo_root: repo_root.clone(),
            kind,
            target,
            initial_stage: BranchOpStage::Queued,
            stage: BranchOpStage::Queued,
            cancellable: false,
            cancel: cancel.clone(),
        });
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        let tx_stage = tx.clone();
        let wake_stage = wake.clone();
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let spawn = std::thread::Builder::new()
            .name("kode-branch-op".to_owned())
            .spawn(move || {
                let emit_stage = move |stage: BranchOpStage, cancellable: bool| {
                    super::AsyncGitState::send_and_wake(
                        &tx_stage,
                        wake_stage.as_ref(),
                        AsyncGitEvent::BranchStage {
                            op_id,
                            stage,
                            cancellable,
                        },
                    );
                };
                let result =
                    worker::execute_branch_request(&repo_root, request, &cancel, &emit_stage);
                super::AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::BranchDone { op_id, result },
                );
            });
        if let Err(error) = spawn {
            self.async_git.branch.active = None;
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
            return Err(format!("failed to spawn branch worker: {error}"));
        }
        Ok(op_id)
    }

    pub(crate) fn begin_branch_list_refresh(&mut self, repo_root: PathBuf) -> u64 {
        let op_id = self.async_git.branch.allocate_id();
        self.async_git.branch.list_active = Some(ListOpRecord {
            id: op_id,
            repo_root,
            target: "list branches".to_owned(),
            initial_stage: BranchOpStage::Queued,
        });
        op_id
    }

    pub(crate) fn complete_branch_list_refresh_if_idle(
        &mut self,
        git_updating: bool,
        branch_count: usize,
    ) -> bool {
        if git_updating {
            return false;
        }
        let Some(record) = self.async_git.branch.list_active.take() else {
            return false;
        };
        let result = BranchOpResult::ListRefreshed { branch_count };
        let finished = BranchOpResultRecord {
            id: record.id,
            repo_root: record.repo_root.to_string_lossy().into_owned(),
            kind: BranchOpKind::List,
            target: record.target,
            initial_stage: record.initial_stage,
            stage: BranchOpStage::Completed,
            result,
        };
        self.async_git.branch.last = Some(finished.clone());
        self.async_git.branch.results.push_back(finished);
        true
    }

    pub(crate) const fn is_branch_list_refreshing(&self) -> bool {
        self.async_git.branch.list_active.is_some()
    }

    pub(crate) fn active_branch_op_snapshot(&self) -> Option<BranchOpSnapshot> {
        let active = self.async_git.branch.active.as_ref()?;
        Some(BranchOpSnapshot {
            id: active.id,
            repo_root: active.repo_root.to_string_lossy().into_owned(),
            kind: active.kind,
            target: active.target.clone(),
            initial_stage: active.initial_stage,
            stage: active.stage,
            cancellable: active.cancellable,
        })
    }

    pub(crate) fn take_branch_op_results(&mut self) -> Vec<BranchOpResultRecord> {
        self.async_git.branch.results.drain(..).collect()
    }

    pub(crate) fn cancel_active_branch_op(&mut self) -> bool {
        let Some(active) = self.async_git.branch.active.as_ref() else {
            return false;
        };
        if !active.cancellable {
            return false;
        }
        active.cancel.cancel();
        true
    }

    pub(crate) fn active_branch_op_summary(&self) -> Option<String> {
        let active = self.async_git.branch.active.as_ref()?;
        Some(format!(
            "Git branch operation #{} {} on {} (stage {:?}, repo {})",
            active.id,
            active.kind.label(),
            active.target,
            active.stage,
            active.repo_root.display()
        ))
    }

    /// Spawns a non-blocking full Git Log reload after a branch/worktree change.
    pub(crate) fn spawn_log_reload_async(&mut self) {
        if self.async_git.initial_load_in_flight {
            return;
        }
        self.async_git.initial_load_in_flight = true;
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let root = self.root.clone();
        let filter = self.paginator.filter().clone();
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        let spawn = std::thread::Builder::new()
            .name("kode-branch-log-reload".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let (repo, mut error) = match kode_git::GitCliRepo::open(&root) {
                    Ok(opened) => (Some(opened), None),
                    Err(err) => (None, Some(err.to_string())),
                };
                let mut paginator =
                    kode_git::GraphPaginator::new(filter, super::super::DEFAULT_PAGE_SIZE);
                let (mut refs, mut selected_handle, mut selected_details) =
                    (Vec::new(), None, None);
                if let Some(repo) = repo.as_ref() {
                    match kode_git::load_refs(repo) {
                        Ok(loaded) => refs = loaded,
                        Err(err) => error = Some(err.to_string()),
                    }
                    if error.is_none() {
                        match paginator.load_next_page(repo) {
                            Ok(_) => {
                                if let Some(first) = paginator.commits().first() {
                                    selected_handle = Some(first.handle);
                                    if let Some(oid) = paginator.handles().resolve(first.handle) {
                                        selected_details =
                                            kode_git::load_commit_details(repo, oid, 0).ok();
                                    }
                                }
                            }
                            Err(err) => error = Some(err.to_string()),
                        }
                    }
                }
                super::AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::BranchLogReload(Box::new(InitialLoadPayload {
                        started,
                        repo,
                        refs,
                        paginator,
                        selected_handle,
                        selected_details,
                        error,
                    })),
                );
            });
        if spawn.is_err() {
            self.async_git.initial_load_in_flight = false;
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
        }
    }

    pub(super) fn finish_branch_log_reload(
        &mut self,
        payload: InitialLoadPayload,
    ) -> AsyncGitPollResult {
        self.async_git.initial_load_in_flight = false;
        if let Some(repo) = payload.repo {
            self.repo = Some(repo);
        }
        if let Some(error) = payload.error {
            self.last_error = Some(error);
            return AsyncGitPollResult {
                changed: true,
                refresh_panel: false,
            };
        }
        self.refs = payload.refs;
        self.paginator = payload.paginator;
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.selected_handle = payload.selected_handle;
        self.selected_details = payload.selected_details;
        self.last_error = None;
        self.sync_w9_snapshot();
        self.sync_head_meta_from_commits();
        self.spawn_head_metadata_refresh();
        self.spawn_merged_refs_refresh();
        AsyncGitPollResult {
            changed: true,
            refresh_panel: false,
        }
    }

    pub(crate) fn note_commit_outcome(&mut self, succeeded: bool) {
        self.async_git.branch.commit_succeeded = succeeded;
    }

    pub(crate) fn take_commit_succeeded(&mut self) -> bool {
        std::mem::take(&mut self.async_git.branch.commit_succeeded)
    }

    /// Records the branch label we just checked out so its snapshot arrival is not drift.
    pub(crate) fn note_branch_transition(&mut self, label: &str) {
        self.async_git.branch.pending_branch_label = Some(label.to_owned());
    }

    /// Detects external branch drift via a cheap `.git/HEAD` fingerprint; refresh only on change.
    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "Repo availability and snapshot state are independent runtime facts"
    )]
    pub(crate) fn poll_external_branch_drift(
        &mut self,
        current_branch: Option<String>,
        repo_available: bool,
        git_updating: bool,
    ) -> (bool, bool) {
        if !repo_available {
            self.async_git.branch.observed_branch = None;
            self.async_git.branch.external_refresh_in_flight = false;
            self.async_git.branch.head_fingerprint = None;
            return (false, false);
        }
        let label = current_branch.unwrap_or_default();
        let mut branch_changed = false;
        match self.async_git.branch.observed_branch.as_deref() {
            None => {
                if self.async_git.branch.pending_branch_label.as_deref() == Some(label.as_str()) {
                    self.async_git.branch.pending_branch_label = None;
                }
                self.async_git.branch.observed_branch = Some(label);
            }
            Some(previous) if previous != label => {
                let expected =
                    self.async_git.branch.pending_branch_label.as_deref() == Some(label.as_str());
                self.async_git.branch.pending_branch_label = None;
                self.async_git.branch.observed_branch = Some(label);
                branch_changed = !expected;
            }
            _ => {}
        }
        let now = Instant::now();
        if git_updating {
            self.async_git.branch.external_refresh_in_flight = true;
            return (false, branch_changed);
        }
        self.async_git.branch.external_refresh_in_flight = false;
        let last_check = self.async_git.branch.last_fingerprint_check;
        let check_due = last_check
            .is_none_or(|last| now.duration_since(last) >= HEAD_FINGERPRINT_POLL_INTERVAL);
        if !check_due {
            return (false, branch_changed);
        }
        self.async_git.branch.last_fingerprint_check = Some(now);
        let Some(fingerprint) = self.read_head_fingerprint() else {
            return (false, branch_changed);
        };
        let changed = match &self.async_git.branch.head_fingerprint {
            Some(previous) => previous != &fingerprint,
            // First observation: a switch may have landed before the first poll; reconcile it.
            None => Self::head_ref_short(&fingerprint.0)
                .is_some_and(|name| Some(name) != self.async_git.branch.observed_branch.as_deref()),
        };
        self.async_git.branch.head_fingerprint = Some(fingerprint);
        if changed {
            self.async_git.branch.external_refresh_in_flight = true;
        }
        (changed, branch_changed)
    }

    /// Reads a cheap `.git/HEAD` + resolved ref fingerprint (no subprocess) for idle drift.
    fn read_head_fingerprint(&self) -> Option<HeadFingerprint> {
        let repo = self.repo.as_ref()?;
        let head = std::fs::read(repo.git_dir().join("HEAD")).ok()?;
        let name = std::str::from_utf8(&head).ok()?.strip_prefix("ref:");
        let name = name.map(|rest| rest.trim().to_owned());
        let ref_stat = name.and_then(|name| {
            let loose = repo.common_dir().join(&name);
            let packed = repo.common_dir().join("packed-refs");
            let meta = std::fs::metadata(&loose)
                .or_else(|_| std::fs::metadata(&packed))
                .ok()?;
            Some((meta.len(), meta.modified().ok()))
        });
        Some((head, ref_stat))
    }

    /// Returns the short branch name from raw `HEAD` bytes when it points at `refs/heads/*`.
    fn head_ref_short(head: &[u8]) -> Option<&str> {
        std::str::from_utf8(head)
            .ok()?
            .trim()
            .strip_prefix("ref: refs/heads/")
    }

    /// Spawns a non-blocking `git fetch --prune` tracked branch worker job.
    pub(crate) fn spawn_fetch_async(&mut self) -> Result<(), String> {
        if self.async_git.fetch_in_flight {
            return Ok(());
        }
        self.async_git.fetch_in_flight = true;
        let root = self.root.clone();
        let res = self.start_branch_request(root, BranchOpRequest::Fetch);
        if res.is_err() {
            self.async_git.fetch_in_flight = false;
        }
        res.map(|_| ())
    }

    /// Applies one intermediate stage event to the matching active operation.
    pub(super) fn apply_branch_stage(
        &mut self,
        op_id: u64,
        stage: BranchOpStage,
        cancellable: bool,
    ) -> AsyncGitPollResult {
        if let Some(active) = self.async_git.branch.active.as_mut()
            && active.id == op_id
        {
            active.stage = stage;
            active.cancellable = cancellable;
            return AsyncGitPollResult {
                changed: true,
                refresh_panel: false,
            };
        }
        AsyncGitPollResult::default()
    }

    /// Finalizes one completed branch operation into the UI result queue.
    pub(super) fn apply_branch_done(
        &mut self,
        op_id: u64,
        result: BranchOpResult,
    ) -> AsyncGitPollResult {
        let Some(active) = self.async_git.branch.active.take() else {
            return AsyncGitPollResult::default();
        };
        if active.id != op_id {
            // A fenced project's stale completion is discarded without publishing results.
            return AsyncGitPollResult::default();
        }
        let stage = result.terminal_stage();
        let fetch_succeeded =
            active.kind == BranchOpKind::Fetch && matches!(result, BranchOpResult::Fetched { .. });
        if active.kind == BranchOpKind::Fetch {
            self.async_git.fetch_in_flight = false;
        }
        let record = BranchOpResultRecord {
            id: active.id,
            repo_root: active.repo_root.to_string_lossy().into_owned(),
            kind: active.kind,
            target: active.target,
            initial_stage: active.initial_stage,
            stage,
            result,
        };
        if fetch_succeeded {
            self.async_git
                .pending_notices
                .push_back(tr("git-fetch-done"));
        }
        self.async_git.branch.last = Some(record.clone());
        self.async_git.branch.results.push_back(record);
        AsyncGitPollResult {
            changed: true,
            refresh_panel: false,
        }
    }
}
