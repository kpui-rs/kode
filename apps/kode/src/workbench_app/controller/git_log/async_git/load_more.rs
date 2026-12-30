// @author kongweiguang
#![deny(unsafe_code)]

//! True non-blocking pagination prefetch fenced by `(repo_root, filter_generation, page_cursor)`.

use std::path::PathBuf;
use std::time::Instant;

use kode_git::{GitCliRepo, GitLogFilter, GraphPaginator, should_prefetch_more};

use super::{AsyncGitEvent, AsyncGitPollResult};
use crate::workbench_app::controller::git_log::GitLogController;

/// Identity of one background page request; stale completions are discarded on mismatch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LoadMoreFence {
    pub(super) repo_root: PathBuf,
    pub(super) filter_generation: u64,
    pub(super) page_cursor: usize,
}

/// Completed page payload carrying the cloned paginator advanced on the worker thread.
pub(crate) struct LoadedPage {
    pub(super) paginator: GraphPaginator,
    pub(super) appended: usize,
}

/// Event payload delivered over `AsyncGitEvent::LoadMore` after the worker returns.
pub(crate) struct LoadMorePayload {
    pub(super) fence: LoadMoreFence,
    pub(super) started: Instant,
    pub(super) result: Result<LoadedPage, String>,
}

impl GitLogController {
    /// Clears any in-flight background prefetch fence after a filter or repo reset.
    pub(crate) fn cancel_in_flight_load_more(&mut self) {
        self.async_git.load_more_in_flight = None;
        self.async_git.load_more_failed = false;
    }

    /// Advances the filter generation and installs a clean paginator for a fresh query.
    ///
    /// Clearing the in-flight fence lets the new filter prefetch immediately; any late
    /// completion from the previous generation is rejected by the fence comparison.
    pub(crate) fn reset_paginator_filter(&mut self, filter: GitLogFilter) {
        self.filter_generation = self.filter_generation.wrapping_add(1);
        self.async_git.pending_filter = None;
        let mut paginator = self.paginator.clone();
        paginator.reset_with_filter(filter);
        self.paginator = paginator;
        self.cancel_in_flight_load_more();
    }

    /// Returns the active filter (pending async filter if a reload is in flight).
    pub(crate) fn active_filter(&self) -> &GitLogFilter {
        self.async_git
            .pending_filter
            .as_ref()
            .unwrap_or_else(|| self.paginator.filter())
    }

    /// Schedules an async filter reload without wiping displayed rows before completion.
    ///
    /// Keeping the committed list visible while `loading == true` prevents flashing a false
    /// `0 commits` empty state during the background `git log` round-trip.
    pub(in crate::workbench_app::controller::git_log) fn apply_filter_async(&mut self, filter: GitLogFilter) {
        self.filter_generation = self.filter_generation.wrapping_add(1);
        self.async_git.pending_filter = Some(filter);
        self.last_error = None;
        self.graph_scroll_offset = 0;
        self.cancel_in_flight_load_more();
        self.spawn_log_reload_async();
    }

    /// Installs an explicit paginator instance in unit tests with a fresh generation fence.
    #[cfg(test)]
    pub(crate) fn set_paginator_for_test(&mut self, paginator: GraphPaginator) {
        self.filter_generation = self.filter_generation.wrapping_add(1);
        self.paginator = paginator;
        self.cancel_in_flight_load_more();
    }

    /// Returns the active repository worktree root used in the prefetch fence.
    pub(in crate::workbench_app::controller::git_log) fn current_repo_root(&self) -> PathBuf {
        self.repo.as_ref().map_or_else(
            || self.root.clone(),
            |repo| repo.worktree_dir().to_path_buf(),
        )
    }

    /// Dispatches the next graph page on a worker thread without touching UI state.
    pub(crate) fn request_load_more_async(&mut self) -> Result<bool, String> {
        if !self.paginator.has_more() || self.async_git.load_more_in_flight.is_some() {
            return Ok(false);
        }
        if self.repo.is_none() {
            if self.service.is_none() && !self.async_git.load_requested {
                self.ensure_loaded();
                return Ok(false);
            }
            self.ensure_repo()?;
        }
        let fence = LoadMoreFence {
            repo_root: self.current_repo_root(),
            filter_generation: self.filter_generation,
            page_cursor: self.paginator.commits().len(),
        };
        let started = Instant::now();
        let mut paginator = self.paginator.clone();
        let root = self.root.clone();
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        self.async_git.load_more_failed = false;
        self.async_git.load_more_in_flight = Some(fence.clone());
        self.async_git.load_more_spawn_count =
            self.async_git.load_more_spawn_count.saturating_add(1);
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let spawn = std::thread::Builder::new()
            .name("kode-git-log-more".to_owned())
            .spawn(move || {
                let result = (|| -> Result<LoadedPage, String> {
                    let repo = GitCliRepo::open(&root).map_err(|error| error.to_string())?;
                    let appended = paginator
                        .load_next_page(&repo)
                        .map_err(|error| error.to_string())?;
                    Ok(LoadedPage {
                        paginator,
                        appended,
                    })
                })();
                super::state::AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::LoadMore(Box::new(LoadMorePayload {
                        fence,
                        started,
                        result,
                    })),
                );
            });
        if spawn.is_err() {
            self.async_git.load_more_in_flight = None;
            self.async_git.load_more_failed = true;
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
            return Err("failed to spawn git log prefetch worker".to_owned());
        }
        Ok(true)
    }

    /// Explicit non-blocking load-more request used by retry and command routes.
    pub(crate) fn load_more(&mut self) -> Result<(), String> {
        let _ = self.request_load_more_async()?;
        Ok(())
    }

    /// Triggers background prefetch when the viewport enters `PREFETCH = 100` rows of the tail.
    pub(crate) fn maybe_prefetch_more_async(&mut self, visible_rows: usize) -> bool {
        let loaded = self.paginator.commits().len();
        if !should_prefetch_more(
            self.graph_scroll_offset,
            visible_rows,
            loaded,
            self.paginator.has_more(),
        ) {
            return false;
        }
        if self.async_git.load_more_in_flight.is_some() {
            return false;
        }
        if self.repo.is_none() && self.service.is_none() {
            return false;
        }
        self.request_load_more_async().unwrap_or(false)
    }

    /// Applies a completed background page, preserving the visible top commit anchor.
    pub(super) fn finish_load_more(&mut self, payload: LoadMorePayload) -> AsyncGitPollResult {
        if self.async_git.load_more_in_flight.as_ref() == Some(&payload.fence) {
            self.async_git.load_more_in_flight = None;
        }
        let current = payload.fence.repo_root == self.current_repo_root()
            && payload.fence.filter_generation == self.filter_generation
            && payload.fence.page_cursor == self.paginator.commits().len();
        if !current {
            return AsyncGitPollResult::default();
        }
        match payload.result {
            Ok(page) => {
                let previous_len = self.paginator.commits().len();
                if page.paginator.commits().len() < previous_len {
                    return AsyncGitPollResult::default();
                }
                self.paginator = page.paginator;
                // Appending only extends the tail, so the current top offset stays visually stable.
                if !self.paginator.commits().is_empty() {
                    self.graph_scroll_offset = self
                        .graph_scroll_offset
                        .min(self.paginator.commits().len().saturating_sub(1));
                }
                if page.appended > 0 {
                    self.e4.next_batch_size =
                        kode_git::next_doubling_batch(self.e4.next_batch_size);
                }
                self.async_git.load_more_failed = false;
                self.record_console("git log (next page)", payload.started, Some(0), "");
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: false,
                }
            }
            Err(message) => {
                self.record_console("git log (next page)", payload.started, Some(1), &message);
                self.async_git.load_more_failed = true;
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: false,
                }
            }
        }
    }
}
