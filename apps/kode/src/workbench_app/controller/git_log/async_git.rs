// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking async Git job dispatch, metadata cache, and `AsyncWakeHandle` draining.
//!
//! All mutating and object-reading Git subprocesses run on dedicated worker threads through
//! `exec_worker::spawn_git_async` / `spawn_diff_extras_async`. Completion payloads arrive over
//! an `mpsc` channel, wake the host loop via `AsyncWakeHandle::notify()`, and are drained
//! non-blockingly inside `poll_async_git()`.

mod branch;
mod handlers;
mod load_more;
mod routing;
mod state;

use std::collections::BTreeSet;
use std::time::Instant;

use self::load_more::LoadMorePayload;
pub(super) use self::state::AsyncGitState;
use super::GitLogController;
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::controller::git_commit::branch_ops::types::{
    BranchOpResult, BranchOpStage,
};
use crate::workbench_app::git::exec_worker::{
    DiffExtraPayloads, GitOpResult, spawn_diff_extras_async, spawn_git_async,
};

/// Cache key fencing asynchronous diff extra payloads against stale diff snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DiffExtrasKey {
    pub(super) path: String,
    pub(super) is_conflict: bool,
    pub(super) snapshot_seq: u64,
}

/// Non-blocking snapshot of `HEAD` metadata used by Amend and Undo Last Commit guards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CachedHeadMeta {
    pub(crate) has_head: bool,
    pub(crate) has_parent: bool,
    pub(crate) short_oid: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) full_message: Option<String>,
}

/// Payload returned by the non-blocking initial Git Log load when opening the panel lazily.
pub(super) struct InitialLoadPayload {
    pub(super) req_gen: u64,
    pub(super) repo_root: std::path::PathBuf,
    pub(super) started: Instant,
    pub(super) repo: Option<kode_git::GitCliRepo>,
    pub(super) refs: Vec<kode_git::GitRefEntry>,
    pub(super) paginator: kode_git::GraphPaginator,
    pub(super) selected_handle: Option<kode_git::CommitHandle>,
    pub(super) selected_details: Option<kode_git::CommitDetails>,
    pub(super) error: Option<String>,
}

/// Typed completion payload emitted by background Git worker threads.
pub(super) enum AsyncGitEvent {
    InitialLoad(Box<InitialLoadPayload>),
    BranchLogReload(Box<InitialLoadPayload>),
    CommitDetails(Box<routing::CommitDetailsPayload>),
    MenuOp {
        label: &'static str,
        success_notice: String,
        can_enter_conflict: bool,
        backup_ref: Option<String>,
        started: Instant,
        result: Result<GitOpResult, String>,
    },
    CommitOp {
        label: String,
        ok_notice: String,
        started: Instant,
        result: Result<GitOpResult, String>,
    },
    BranchDelete {
        branch: String,
        force: bool,
        started: Instant,
        result: Result<GitOpResult, String>,
    },
    BranchMerge {
        source: String,
        started: Instant,
        result: Result<GitOpResult, String>,
    },
    HeadMessage {
        message: Option<String>,
    },
    BranchStage {
        op_id: u64,
        stage: BranchOpStage,
        cancellable: bool,
    },
    BranchDone {
        op_id: u64,
        result: BranchOpResult,
    },
    MergedRefs {
        refs: BTreeSet<String>,
    },
    DiffExtras {
        key: DiffExtrasKey,
        extras: DiffExtraPayloads,
    },
    LoadMore(Box<LoadMorePayload>),
}

/// Outcome flags produced when draining completed background Git events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AsyncGitPollResult {
    /// Whether UI redraw should be scheduled.
    pub(crate) changed: bool,
    /// Whether `GitPanel` status/branch metadata should also be refreshed.
    pub(crate) refresh_panel: bool,
}

impl GitLogController {
    /// Installs the coalesced wakeup handle used when background Git jobs finish.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        self.async_git.wake = Some(wake);
    }

    /// Returns whether any background Git worker job is currently in flight.
    #[cfg(test)]
    pub(crate) const fn has_async_git_in_flight(&self) -> bool {
        self.async_git.active_jobs > 0
    }

    /// A8: fences every in-flight Git Log background job so results for a previous project can
    /// never be applied after the project changes. Flags are reset and queued notices dropped.
    pub(crate) fn fence_async_git(&mut self) {
        self.async_git.fetch_in_flight = false;
        self.async_git.head_msg_in_flight = false;
        self.async_git.merged_in_flight = false;
        self.async_git.initial_load_in_flight = false;
        self.async_git.load_requested = false;
        self.async_git.load_more_in_flight = None;
        self.async_git.load_more_failed = false;
        self.async_git.diff_extras_in_flight = None;
        self.async_git.diff_extras_cache = None;
        self.async_git.branch.fence();
        self.async_git.active_jobs = 0;
        self.async_git.pending_notices.clear();
    }

    /// Drains pending user-facing notices produced by completed background Git operations.
    pub(crate) fn take_async_notices(&mut self) -> Vec<String> {
        self.async_git.pending_notices.drain(..).collect()
    }

    /// Returns cached `HEAD` metadata (populated in-memory from loaded commits + async full msg).
    pub(crate) const fn cached_head_meta(&self) -> &CachedHeadMeta {
        &self.async_git.head_meta
    }

    /// Returns whether `full_ref` is known to be merged into `HEAD` from the async cache.
    ///
    /// Defaults conservatively to `false` while pending so unmerged branches are never deleted
    /// accidentally without explicit force confirmation.
    pub(crate) fn is_ref_merged_cached(&self, full_ref: &str) -> bool {
        self.async_git.merged_refs.contains(full_ref)
    }

    /// Updates in-memory `HEAD` metadata directly from loaded commits without spawning Git.
    pub(super) fn sync_head_meta_from_commits(&mut self) {
        if let Some(head) = self.paginator.commits().first() {
            let oid_changed =
                self.async_git.head_meta.short_oid.as_deref() != Some(head.short_oid.as_str());
            self.async_git.head_meta.has_head = true;
            self.async_git.head_meta.has_parent = !head.parents.is_empty();
            self.async_git.head_meta.short_oid = Some(head.short_oid.clone());
            self.async_git.head_meta.subject = Some(head.subject.clone());
            if oid_changed {
                self.async_git.head_meta.full_message = None;
            }
        } else {
            self.async_git.head_meta = CachedHeadMeta::default();
        }
    }

    /// Shared non-blocking job spawner keeping `active_jobs` and wake signaling uniform.
    fn dispatch_git_job(
        &mut self,
        args: Vec<String>,
        literal_pathspecs: bool,
        map_event: impl FnOnce(Instant, Result<GitOpResult, String>) -> AsyncGitEvent + Send + 'static,
    ) -> Result<(), String> {
        let started = Instant::now();
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let res = spawn_git_async(self.root.clone(), args, literal_pathspecs, move |result| {
            AsyncGitState::send_and_wake(&tx, wake.as_ref(), map_event(started, result));
        });
        if res.is_err() {
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
        }
        res
    }

    /// Spawns a single-flight background initial load of refs, graph page 1, and HEAD details.
    pub(super) fn spawn_initial_load_async(&mut self) {
        if self.async_git.initial_load_in_flight {
            return;
        }
        self.async_git.latest_log_gen = self.async_git.latest_log_gen.wrapping_add(1);
        let req_gen = self.async_git.latest_log_gen;
        self.async_git.log_cancel_gen.store(req_gen, std::sync::atomic::Ordering::Release);
        let cancel_gen = std::sync::Arc::clone(&self.async_git.log_cancel_gen);
        self.async_git.initial_load_in_flight = true;
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let root = self.root.clone();
        let filter = self.paginator.filter().clone();
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        let spawn = std::thread::Builder::new()
            .name("kode-git-log-init".to_owned())
            .spawn(move || {
                let started = Instant::now();
                if cancel_gen.load(std::sync::atomic::Ordering::Acquire) != req_gen {
                    return;
                }
                let (repo, mut error) = match kode_git::GitCliRepo::open(&root) {
                    Ok(opened) => (Some(opened), None),
                    Err(e) => (None, Some(e.to_string())),
                };
                let mut paginator = kode_git::GraphPaginator::new(filter, super::DEFAULT_PAGE_SIZE);
                let (mut refs, mut selected_handle, mut selected_details) =
                    (Vec::new(), None, None);
                if let Some(r) = repo.as_ref() {
                    match kode_git::load_refs(r) {
                        Ok(loaded) => refs = loaded,
                        Err(e) => error = Some(e.to_string()),
                    }
                    if error.is_none() {
                        match paginator.load_next_page(r) {
                            Ok(_) => {
                                if let Some(first) = paginator.commits().first() {
                                    selected_handle = Some(first.handle);
                                    if let Some(oid) = paginator.handles().resolve(first.handle) {
                                        selected_details =
                                            kode_git::load_commit_details(r, oid, 0).ok();
                                    }
                                }
                            }
                            Err(e) => error = Some(e.to_string()),
                        }
                    }
                }
                AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::InitialLoad(Box::new(InitialLoadPayload {
                        req_gen,
                        repo_root: root,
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

    /// Spawns a single-flight background read of `HEAD`'s full commit message for Amend autofill.
    pub(crate) fn spawn_head_metadata_refresh(&mut self) {
        if self.repo.is_none() || self.async_git.head_msg_in_flight {
            return;
        }
        if !self.async_git.head_meta.has_head {
            self.async_git.head_meta.full_message = None;
            return;
        }
        self.async_git.head_msg_in_flight = true;
        let args = ["log", "-1", "--format=%B", "HEAD"]
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        if self
            .dispatch_git_job(args, false, |_, res| {
                let message = res.ok().filter(|r| r.success).and_then(|r| {
                    let msg = String::from_utf8_lossy(&r.stdout).trim().to_owned();
                    (!msg.is_empty()).then_some(msg)
                });
                AsyncGitEvent::HeadMessage { message }
            })
            .is_err()
        {
            self.async_git.head_msg_in_flight = false;
        }
    }

    /// Spawns a single-flight `git for-each-ref --merged HEAD` scan to cache merged branches.
    pub(crate) fn spawn_merged_refs_refresh(&mut self) {
        if self.repo.is_none() || self.async_git.merged_in_flight {
            return;
        }
        self.async_git.merged_in_flight = true;
        let args = [
            "for-each-ref",
            "--merged",
            "HEAD",
            "--format=%(refname)",
            "refs/heads",
        ]
        .into_iter()
        .map(ToOwned::to_owned)
        .collect();
        if self
            .dispatch_git_job(args, false, |_, res| {
                let refs = res
                    .ok()
                    .filter(|r| r.success)
                    .map(|r| {
                        String::from_utf8_lossy(&r.stdout)
                            .lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty())
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                AsyncGitEvent::MergedRefs { refs }
            })
            .is_err()
        {
            self.async_git.merged_in_flight = false;
        }
    }

    /// Spawns a non-blocking commit context menu or repo-op Git command.
    pub(super) fn spawn_menu_op(
        &mut self,
        args: Vec<String>,
        label: &'static str,
        success_notice: String,
        can_enter_conflict: bool,
        backup_ref: Option<String>,
    ) -> Result<(), String> {
        self.dispatch_git_job(args, false, move |started, result| AsyncGitEvent::MenuOp {
            label,
            success_notice,
            can_enter_conflict,
            backup_ref,
            started,
            result,
        })
    }

    /// Spawns a non-blocking Commit panel Git action (restore/pull/push/undo/update-ref).
    pub(crate) fn spawn_commit_op(
        &mut self,
        args: Vec<String>,
        literal_pathspecs: bool,
        label: String,
        ok_notice: String,
    ) -> Result<(), String> {
        self.dispatch_git_job(args, literal_pathspecs, move |started, result| {
            AsyncGitEvent::CommitOp {
                label,
                ok_notice,
                started,
                result,
            }
        })
    }

    /// Spawns a non-blocking local branch delete command (`-d` or `-D`).
    pub(crate) fn spawn_branch_delete(
        &mut self,
        branch: String,
        force: bool,
    ) -> Result<(), String> {
        let flag = if force { "-D" } else { "-d" };
        let args = vec!["branch".to_owned(), flag.to_owned(), branch.clone()];
        self.dispatch_git_job(args, false, move |started, result| {
            AsyncGitEvent::BranchDelete {
                branch,
                force,
                started,
                result,
            }
        })
    }

    /// Spawns a non-blocking `git merge --no-edit <source>` worker job.
    pub(crate) fn spawn_branch_merge(&mut self, source: String) -> Result<(), String> {
        let args = vec!["merge".to_owned(), "--no-edit".to_owned(), source.clone()];
        self.dispatch_git_job(args, false, move |started, result| {
            AsyncGitEvent::BranchMerge {
                source,
                started,
                result,
            }
        })
    }

    /// Requests asynchronous image blobs / conflict stage texts for the active diff snapshot.
    pub(super) fn request_diff_extras_async(&mut self, path: &str, is_conflict: bool) {
        if !(kode_git::is_image_path(path) || is_conflict) {
            self.async_git.diff_extras_cache = None;
            self.async_git.diff_extras_in_flight = None;
            return;
        }
        let key = DiffExtrasKey {
            path: path.to_owned(),
            is_conflict,
            snapshot_seq: self.diff_snapshot_seq,
        };
        if self
            .async_git
            .diff_extras_cache
            .as_ref()
            .is_some_and(|(k, _)| k == &key)
            || self.async_git.diff_extras_in_flight.as_ref() == Some(&key)
        {
            return;
        }
        self.async_git.diff_extras_in_flight = Some(key.clone());
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let res = spawn_diff_extras_async(
            self.root.clone(),
            path.to_owned(),
            is_conflict,
            move |extras| {
                AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::DiffExtras { key, extras },
                );
            },
        );
        if res.is_err() {
            self.async_git.diff_extras_in_flight = None;
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
        }
    }

    /// Returns cached diff extra payloads matching `(path, is_conflict, diff_snapshot_seq)` in O(1).
    pub(super) fn cached_diff_extras(&self, path: &str, is_conflict: bool) -> DiffExtraPayloads {
        match self.async_git.diff_extras_cache.as_ref() {
            Some((key, extras))
                if key.path == path
                    && key.is_conflict == is_conflict
                    && key.snapshot_seq == self.diff_snapshot_seq =>
            {
                extras.clone()
            }
            _ => DiffExtraPayloads::default(),
        }
    }

    /// Non-blockingly drains all completed async Git worker events from the channel.
    pub(crate) fn poll_async_git(&mut self) -> AsyncGitPollResult {
        let mut out = AsyncGitPollResult::default();
        while let Ok(event) = self.async_git.rx.try_recv() {
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
            let event_out = self.apply_async_git_event(event);
            out.changed |= event_out.changed;
            out.refresh_panel |= event_out.refresh_panel;
        }
        out
    }

    /// Waits for all in-flight Git jobs; explicit flags gate idle since `active_jobs` saturates.
    #[cfg(test)]
    pub(crate) fn drain_async_git_until_idle(
        &mut self,
        timeout: std::time::Duration,
    ) -> AsyncGitPollResult {
        let deadline = Instant::now() + timeout;
        let mut combined = AsyncGitPollResult::default();
        loop {
            let step = self.poll_async_git();
            combined.changed |= step.changed;
            combined.refresh_panel |= step.refresh_panel;
            let g = &self.async_git;
            let outstanding = g.active_jobs > 0 || g.initial_load_in_flight || g.head_msg_in_flight || g.merged_in_flight || g.fetch_in_flight || g.load_more_in_flight.is_some() || g.diff_extras_in_flight.is_some() || g.branch_active();
            if !outstanding || Instant::now() >= deadline {
                return combined;
            }
            std::thread::yield_now();
        }
    }
}
