// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking, generation-fenced Diff loading so multi-repo clicks never stall the UI thread.

use std::path::PathBuf;
use std::time::Instant;

use kode_buffer::DocumentRevision;
use kode_git::diff_engine::{RepoDiffRequest, compute_repo_diff_document_with_request};
use kode_git::{
    DiffCompareMode, DiffDocument, DiffSnapshot, DiffWhitespacePolicy, GitCliRepo,
    RepositoryRevision, StageCheckState, build_change_entries, unmerged_conflict_paths,
};

use super::GitLogController;
use crate::workbench_app::controller::git_log::async_git::{
    AsyncGitEvent, AsyncGitPollResult, AsyncGitState,
};

/// Completed background diff computation fenced by `(snapshot_id, repo_root)`.
pub(in crate::workbench_app::controller::git_log) struct DiffOpenPayload {
    pub(super) snapshot_id: u64,
    pub(super) repo_root: PathBuf,
    pub(super) path: String,
    pub(super) old_path: Option<String>,
    pub(super) started: Instant,
    pub(super) repo: Option<GitCliRepo>,
    pub(super) result: Result<DiffDocument, String>,
}

/// Resolves the preferred diff mode from a file's stage state when cache had no entry.
const fn mode_for_stage_state(stage_state: Option<StageCheckState>) -> DiffCompareMode {
    match stage_state {
        Some(StageCheckState::Conflict) => DiffCompareMode::Conflict,
        Some(StageCheckState::FullyStaged) => DiffCompareMode::HeadVsIndex,
        _ => DiffCompareMode::IndexVsWorktree,
    }
}

/// Builds an empty placeholder `DiffDocument` synchronously with zero Git subprocesses.
fn placeholder_diff_doc(
    snapshot_id: u64,
    path: String,
    mode: DiffCompareMode,
    policy: DiffWhitespacePolicy,
) -> Option<DiffDocument> {
    let snap = DiffSnapshot::compute(
        "",
        "",
        RepositoryRevision::new(snapshot_id),
        DocumentRevision::new(1),
    )
    .ok()?;
    Some(DiffDocument::from_snapshot(
        snapshot_id,
        path,
        mode,
        snap,
        policy,
    ))
}

impl GitLogController {
    /// Opens a repository diff asynchronously so the UI thread returns immediately without spawning Git.
    ///
    /// Installs a lightweight placeholder `DiffDocument` synchronously (keeping `is_diff_active()`
    /// and the Side-by-Side tab immediately responsive), then computes the real diff on a worker
    /// thread and wakes the host loop through `AsyncWakeHandle`.
    pub(crate) fn open_diff_path_async(
        &mut self,
        repo_root: PathBuf,
        path: String,
        old_path: Option<String>,
        mode: DiffCompareMode,
        resolve_mode_from_status: bool,
    ) {
        self.diff_snapshot_seq = self.diff_snapshot_seq.saturating_add(1);
        let req_seq = self.diff_snapshot_seq;
        let policy = if self.ignore_whitespace {
            DiffWhitespacePolicy::IgnoreWhitespace
        } else {
            DiffWhitespacePolicy::Exact
        };
        if self.diff_file_list.is_empty() || self.diff_file_list.len() == 1 {
            self.diff_file_list = vec![(path.clone(), old_path.clone())];
            self.diff_file_index = 0;
        }
        self.diff_scroll_row = 0;
        self.reset_diff_horizontal_scroll();
        self.e4.standalone_diff_sides = None;
        self.e4.dd14.line_selection.clear();
        self.diff_doc = placeholder_diff_doc(req_seq, path.clone(), mode.clone(), policy);
        self.async_git.diff_open_in_flight = Some(req_seq);
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);

        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        let spawn = std::thread::Builder::new()
            .name("kode-git-diff-open".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let (repo, result) =
                    compute_diff_on_worker(&repo_root, req_seq, &path, old_path.as_deref(), mode, policy, resolve_mode_from_status);
                AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::DiffOpen(Box::new(DiffOpenPayload {
                        snapshot_id: req_seq,
                        repo_root,
                        path,
                        old_path,
                        started,
                        repo,
                        result,
                    })),
                );
            });
        if spawn.is_err() {
            self.async_git.diff_open_in_flight = None;
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
        }
    }

    /// Applies one completed background diff computation when its snapshot fence still matches.
    pub(in crate::workbench_app::controller::git_log) fn finish_diff_open(
        &mut self,
        payload: DiffOpenPayload,
    ) -> AsyncGitPollResult {
        if payload.snapshot_id != self.diff_snapshot_seq || payload.repo_root != self.root {
            return AsyncGitPollResult::default();
        }
        if self.async_git.diff_open_in_flight == Some(payload.snapshot_id) {
            self.async_git.diff_open_in_flight = None;
        }
        if self.repo.is_none()
            && let Some(repo) = payload.repo
        {
            self.repo = Some(repo);
        }
        match payload.result {
            Ok(doc) => {
                self.record_console("git diff", payload.started, Some(0), "");
                if self.diff_file_list.is_empty() {
                    self.diff_file_list = vec![(payload.path, payload.old_path)];
                    self.diff_file_index = 0;
                }
                let is_conflict =
                    matches!(doc.mode().side_badges(), ("CONFLICT", _) | (_, "CONFLICT"));
                let doc_path = doc.path().to_owned();
                self.e4.standalone_diff_sides = None;
                self.diff_doc = Some(doc);
                self.e4.dd14.line_selection.clear();
                self.request_diff_extras_async(&doc_path, is_conflict);
                if is_conflict {
                    self.sync_active_merge_session();
                }
                self.reconcile_active_hunk(None, 0);
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: false,
                }
            }
            Err(msg) => {
                self.record_console("git diff", payload.started, Some(1), &msg);
                self.last_error = Some(msg);
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: false,
                }
            }
        }
    }
}

fn compute_diff_on_worker(
    repo_root: &PathBuf,
    snapshot_id: u64,
    path: &str,
    old_path: Option<&str>,
    initial_mode: DiffCompareMode,
    policy: DiffWhitespacePolicy,
    resolve_mode_from_status: bool,
) -> (Option<GitCliRepo>, Result<DiffDocument, String>) {
    let repo = match GitCliRepo::open(repo_root) {
        Ok(repo) => repo,
        Err(err) => return (None, Err(err.to_string())),
    };
    let mut mode = initial_mode;
    if resolve_mode_from_status
        && let Ok(snap) = repo.status()
    {
        let stage_state = build_change_entries(snap.entries())
            .into_iter()
            .find(|e| e.path() == path)
            .map(|e| e.stage_state());
        mode = mode_for_stage_state(stage_state);
    }
    if !matches!(
        mode,
        DiffCompareMode::CommitVsParent { .. }
            | DiffCompareMode::Conflict
            | DiffCompareMode::RefVsWorktree { .. }
    ) && unmerged_conflict_paths(&repo).iter().any(|p| p == path)
    {
        mode = DiffCompareMode::Conflict;
    }
    let result = compute_repo_diff_document_with_request(
        &repo,
        RepoDiffRequest {
            snapshot_id,
            relative_path: path,
            old_relative_path: old_path,
            mode,
            whitespace_policy: policy,
            repository_revision: RepositoryRevision::new(snapshot_id),
            document_revision: DocumentRevision::new(1),
        },
    )
    .map_err(|err| err.to_string());
    (Some(repo), result)
}
