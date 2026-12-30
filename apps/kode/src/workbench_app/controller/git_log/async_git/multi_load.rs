// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking multi-repository merged commit log loading and handle-to-repo metadata tracking.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use kode_git::{
    CommitDetails, CommitHandle, DEFAULT_REPO_SCAN_DEPTH, GitCliRepo, GitLogFilter, GitRefEntry,
    GraphPaginator, MERGED_LOG_PER_REPO_LIMIT, MERGED_LOG_TOTAL_LIMIT, discover_workspace_repos,
    load_commit_details, load_merged_log, load_refs,
};

use super::{AsyncGitEvent, AsyncGitState};
use crate::workbench_app::controller::git_log::GitLogController;

/// Owning repository metadata stored per `CommitHandle` inside a merged Git Log snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workbench_app::controller::git_log) struct CommitRepoMeta {
    pub(in crate::workbench_app::controller::git_log) name: String,
    pub(in crate::workbench_app::controller::git_log) root: PathBuf,
}

/// Payload returned by background initial or reload Git Log jobs (single-repo or merged multi-repo).
pub(in crate::workbench_app::controller::git_log) struct InitialLoadPayload {
    pub(super) req_gen: u64,
    pub(super) repo_root: PathBuf,
    pub(super) started: Instant,
    pub(super) repo: Option<GitCliRepo>,
    pub(super) refs: Vec<GitRefEntry>,
    pub(super) paginator: GraphPaginator,
    pub(super) selected_handle: Option<CommitHandle>,
    pub(super) selected_details: Option<CommitDetails>,
    pub(super) commit_repos: HashMap<CommitHandle, CommitRepoMeta>,
    pub(super) all_repo_names: Vec<String>,
    pub(super) discovered_repos: Vec<(String, PathBuf)>,
    pub(super) error: Option<String>,
}

/// Context passed into the background Git Log reload worker thread.
pub(super) struct LogLoadRequest {
    pub(super) req_gen: u64,
    pub(super) fence_root: PathBuf,
    pub(super) workspace_root: PathBuf,
    pub(super) repo_filter_root: Option<PathBuf>,
    pub(super) filter: GitLogFilter,
    pub(super) base_paginator: GraphPaginator,
    pub(super) cancel_gen: Arc<std::sync::atomic::AtomicU64>,
    pub(super) is_initial: bool,
}

/// Runs a single-repo or merged multi-repo Git Log load entirely off the UI thread.
pub(super) fn execute_log_load(req: LogLoadRequest) -> Option<InitialLoadPayload> {
    let started = Instant::now();
    let is_stale = || req.cancel_gen.load(Ordering::Acquire) != req.req_gen;
    if is_stale() {
        return None;
    }

    let discovered = discover_workspace_repos(&req.workspace_root, DEFAULT_REPO_SCAN_DEPTH);
    let all_repo_names: Vec<String> = discovered.iter().map(|r| r.name.clone()).collect();
    let discovered_repos: Vec<(String, PathBuf)> = discovered
        .iter()
        .map(|r| (r.name.clone(), r.dirs.worktree_root.clone()))
        .collect();

    if req.repo_filter_root.is_none() && discovered.len() > 1 {
        return execute_merged_multi_repo_load(req, &discovered, started, all_repo_names, discovered_repos);
    }

    let target_root = req
        .repo_filter_root
        .clone()
        .unwrap_or_else(|| req.fence_root.clone());
    execute_single_repo_load(req, &target_root, started, all_repo_names, discovered_repos)
}

fn execute_merged_multi_repo_load(
    req: LogLoadRequest,
    discovered: &[kode_git::DiscoveredRepo],
    started: Instant,
    all_repo_names: Vec<String>,
    discovered_repos: Vec<(String, PathBuf)>,
) -> Option<InitialLoadPayload> {
    let is_stale = || req.cancel_gen.load(Ordering::Acquire) != req.req_gen;
    let primary_root = if req.fence_root.exists() {
        req.fence_root.as_path()
    } else {
        discovered[0].dirs.worktree_root.as_path()
    };
    let repo = GitCliRepo::open(primary_root).ok();
    let refs = repo
        .as_ref()
        .and_then(|r| load_refs(r).ok())
        .unwrap_or_default();
    if is_stale() {
        return None;
    }
    let entries = load_merged_log(
        discovered,
        &req.filter,
        MERGED_LOG_PER_REPO_LIMIT,
        MERGED_LOG_TOTAL_LIMIT,
    );
    if is_stale() {
        return None;
    }
    let mut paginator = GraphPaginator::new(req.filter, MERGED_LOG_TOTAL_LIMIT);
    let mut commit_repos = HashMap::with_capacity(entries.len());
    for entry in entries {
        let before = paginator.commits().len();
        let _ = paginator.push_raw_page(vec![entry.record], false);
        if paginator.commits().len() > before
            && let Some(commit) = paginator.commits().last()
        {
            commit_repos.insert(
                commit.handle,
                CommitRepoMeta {
                    name: entry.repo_name,
                    root: entry.repo_root,
                },
            );
        }
    }
    let (mut selected_handle, mut selected_details) = (None, None);
    if !is_stale()
        && let Some(first) = paginator.commits().first()
    {
        selected_handle = Some(first.handle);
        let owner_root = commit_repos
            .get(&first.handle)
            .map_or(primary_root, |meta| meta.root.as_path());
        if let Ok(owner_repo) = GitCliRepo::open(owner_root)
            && let Some(oid) = paginator.handles().resolve(first.handle)
        {
            selected_details = load_commit_details(&owner_repo, oid, 0).ok();
        }
    }
    Some(InitialLoadPayload {
        req_gen: req.req_gen,
        repo_root: req.fence_root,
        started,
        repo,
        refs,
        paginator,
        selected_handle,
        selected_details,
        commit_repos,
        all_repo_names,
        discovered_repos,
        error: None,
    })
}

fn execute_single_repo_load(
    req: LogLoadRequest,
    target_root: &Path,
    started: Instant,
    all_repo_names: Vec<String>,
    discovered_repos: Vec<(String, PathBuf)>,
) -> Option<InitialLoadPayload> {
    let is_stale = || req.cancel_gen.load(Ordering::Acquire) != req.req_gen;
    let mut paginator = req.base_paginator;
    paginator.reset_with_filter(req.filter);
    let (repo, mut error) = match GitCliRepo::open(target_root) {
        Ok(opened) => (Some(opened), None),
        Err(err) => (None, Some(err.to_string())),
    };
    let (mut refs, mut selected_handle, mut selected_details) = (Vec::new(), None, None);
    let mut commit_repos = HashMap::new();
    let repo_name = target_root
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("repo")
        .to_owned();
    if !is_stale()
        && let Some(repo_ref) = repo.as_ref()
    {
        match load_refs(repo_ref) {
            Ok(loaded) => refs = loaded,
            Err(err) => error = Some(err.to_string()),
        }
        if error.is_none() && !is_stale() {
            match paginator.load_next_page(repo_ref) {
                Ok(_) => {
                    for commit in paginator.commits() {
                        commit_repos.insert(
                            commit.handle,
                            CommitRepoMeta {
                                name: repo_name.clone(),
                                root: target_root.to_path_buf(),
                            },
                        );
                    }
                    if !is_stale()
                        && let Some(first) = paginator.commits().first()
                    {
                        selected_handle = Some(first.handle);
                        if let Some(oid) = paginator.handles().resolve(first.handle) {
                            selected_details = load_commit_details(repo_ref, oid, 0).ok();
                        }
                    }
                }
                Err(err) => error = Some(err.to_string()),
            }
        }
    }
    if is_stale() {
        return None;
    }
    let _ = req.is_initial;
    Some(InitialLoadPayload {
        req_gen: req.req_gen,
        repo_root: req.fence_root,
        started,
        repo,
        refs,
        paginator,
        selected_handle,
        selected_details,
        commit_repos,
        all_repo_names,
        discovered_repos,
        error,
    })
}

impl GitLogController {
    /// Returns the owning repository root for `handle`, falling back to the active repo root.
    pub(in crate::workbench_app::controller::git_log) fn commit_repo_root_for(
        &self,
        handle: CommitHandle,
    ) -> PathBuf {
        self.e4
            .commit_repos
            .get(&handle)
            .map(|meta| meta.root.clone())
            .unwrap_or_else(|| self.current_repo_root())
    }

    /// Spawns a background initial or reload job supporting merged multi-repo history.
    pub(super) fn spawn_log_job(&mut self, is_initial: bool) {
        self.async_git.latest_log_gen = self.async_git.latest_log_gen.wrapping_add(1);
        let req_gen = self.async_git.latest_log_gen;
        self.async_git
            .log_cancel_gen
            .store(req_gen, Ordering::Release);
        let req = LogLoadRequest {
            req_gen,
            fence_root: self.root.clone(),
            workspace_root: self.e4.workspace_root.clone(),
            repo_filter_root: self.e4.repo_filter_root.clone(),
            filter: self.active_filter().clone(),
            base_paginator: self.paginator.clone(),
            cancel_gen: Arc::clone(&self.async_git.log_cancel_gen),
            is_initial,
        };
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        self.async_git.initial_load_in_flight = true;
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let thread_name = if is_initial {
            "kode-git-log-init"
        } else {
            "kode-branch-log-reload"
        };
        let spawn = std::thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || {
                let event = if let Some(payload) = execute_log_load(req) {
                    if is_initial {
                        AsyncGitEvent::InitialLoad(Box::new(payload))
                    } else {
                        AsyncGitEvent::BranchLogReload(Box::new(payload))
                    }
                } else {
                    AsyncGitEvent::LogJobCancelled
                };
                AsyncGitState::send_and_wake(&tx, wake.as_ref(), event);
            });
        if spawn.is_err() {
            self.async_git.initial_load_in_flight = false;
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
        }
    }
}
