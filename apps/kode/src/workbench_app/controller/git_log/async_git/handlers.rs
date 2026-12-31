// @author kongweiguang
#![deny(unsafe_code)]

//! Completion handlers for draining `AsyncGitEvent` payloads without blocking the UI thread.

use std::time::Instant;

use kode_core::i18n::ArgValue;

use super::{AsyncGitEvent, AsyncGitPollResult};
use crate::workbench_app::controller::git_log::GitLogController;
use crate::workbench_app::git::exec_worker::GitOpResult;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::services::notifications::ToastSeverity;

impl GitLogController {
    pub(super) fn apply_async_git_event(&mut self, event: AsyncGitEvent) -> AsyncGitPollResult {
        match event {
            AsyncGitEvent::InitialLoad(payload) => self.finish_initial_load(*payload),
            AsyncGitEvent::BranchLogReload(payload) => self.finish_branch_log_reload(*payload),
            AsyncGitEvent::LogJobCancelled => AsyncGitPollResult::default(),
            AsyncGitEvent::CommitDetails(payload) => self.finish_commit_details(*payload),
            AsyncGitEvent::MenuOp(payload) => self.finish_menu_op(*payload),
            AsyncGitEvent::StashOp(payload) => self.finish_stash_op(*payload),
            AsyncGitEvent::StashPreview(payload) => self.finish_stash_preview(*payload),
            AsyncGitEvent::CommitOp {
                label,
                cmd_summary,
                ok_notice,
                started,
                result,
            } => self.finish_simple_git_op(&cmd_summary, ok_notice, &label, None, started, result),
            AsyncGitEvent::BranchDelete {
                branch,
                force,
                started,
                result,
            } => self.finish_branch_delete(&branch, force, started, result),
            AsyncGitEvent::BranchMerge {
                source,
                started,
                result,
            } => self.finish_branch_merge(&source, started, result),
            AsyncGitEvent::HeadMessage { message } => {
                self.async_git.head_msg_in_flight = false;
                let changed = self.async_git.head_meta.full_message != message;
                self.async_git.head_meta.full_message = message;
                AsyncGitPollResult {
                    changed,
                    refresh_panel: false,
                }
            }
            AsyncGitEvent::MergedRefs { refs } => {
                self.async_git.merged_in_flight = false;
                let changed = self.async_git.merged_refs != refs;
                self.async_git.merged_refs = refs;
                AsyncGitPollResult {
                    changed,
                    refresh_panel: false,
                }
            }
            AsyncGitEvent::DiffExtras { key, extras } => self.finish_diff_extras(key, extras),
            AsyncGitEvent::DiffOpen(payload) => self.finish_diff_open(*payload),
            AsyncGitEvent::LoadMore(payload) => self.finish_load_more(*payload),
            AsyncGitEvent::BranchStage {
                op_id,
                stage,
                cancellable,
            } => self.apply_branch_stage(op_id, stage, cancellable),
            AsyncGitEvent::BranchDone { op_id, result } => self.apply_branch_done(op_id, result),
        }
    }

    fn finish_initial_load(&mut self, payload: super::InitialLoadPayload) -> AsyncGitPollResult {
        if payload.req_gen != self.async_git.latest_log_gen || payload.repo_root != self.root {
            return AsyncGitPollResult::default();
        }
        self.async_git.initial_load_in_flight = false;
        self.async_git.pending_filter = None;
        if let Some(repo) = payload.repo {
            self.repo = Some(repo);
        }
        if let Some(err) = payload.error {
            self.record_console("git log (async init)", payload.started, Some(1), &err);
            self.last_error = Some(err);
            return AsyncGitPollResult {
                changed: true,
                refresh_panel: false,
            };
        }
        self.refs = payload.refs;
        self.paginator = payload.paginator;
        self.e4.commit_repos = payload.commit_repos;
        self.e4.all_repo_names = payload.all_repo_names;
        self.e4.discovered_repos = payload.discovered_repos;
        self.graph_scroll_offset = 0;
        self.details_scroll_offset = 0;
        self.selected_handle = payload.selected_handle;
        self.selected_details = payload.selected_details;
        self.last_error = None;
        self.record_console("git log --topo-order", payload.started, Some(0), "");
        self.sync_w9_snapshot();
        self.sync_head_meta_from_commits();
        self.spawn_head_metadata_refresh();
        self.spawn_merged_refs_refresh();
        AsyncGitPollResult {
            changed: true,
            refresh_panel: false,
        }
    }

    fn finish_menu_op(&mut self, payload: super::MenuOpPayload) -> AsyncGitPollResult {
        let super::MenuOpPayload {
            repo_root,
            label,
            cmd_summary,
            success_notice,
            can_enter_conflict,
            reloads_worktree,
            backup_ref,
            started,
            result,
        } = payload;
        if can_enter_conflict
            && let Ok(ref res) = result
            && !res.success
        {
            let stdout_lossy = String::from_utf8_lossy(&res.stdout);
            let conflict_paths = kode_git::GitCliRepo::open(&repo_root)
                .ok()
                .map(|repo| kode_git::unmerged_conflict_paths(&repo))
                .unwrap_or_default();
            if !conflict_paths.is_empty()
                || output_mentions_conflict(&res.stderr_redacted, &stdout_lossy)
            {
                let snippet = super::super::console_log::trim_console_snippet(
                    &res.stdout,
                    &res.stderr_redacted,
                );
                self.record_git_console_in_repo(Some(&repo_root), &cmd_summary, started, res.exit_code, &snippet);
                self.async_git.pending_buffer_reload = true;
                self.spawn_log_reload_async();
                let label_text = tr(label);
                let notice = if conflict_paths.is_empty() {
                    tr_args(
                        "git-op-conflict-count",
                        &[
                            ("label", ArgValue::Str(&label_text)),
                            ("count", ArgValue::Int(1)),
                        ],
                    )
                } else {
                    let preview = conflict_paths
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    tr_args(
                        "git-op-conflict-detail",
                        &[
                            ("label", ArgValue::Str(&label_text)),
                            ("count", ArgValue::Int(conflict_paths.len() as i64)),
                            ("paths", ArgValue::Str(&preview)),
                        ],
                    )
                };
                self.async_git.pending_notices.push_back(notice.clone());
                self.async_git.pending_toasts.push_back((ToastSeverity::Warning, notice));
                return AsyncGitPollResult {
                    changed: true,
                    refresh_panel: true,
                };
            }
        }
        if (can_enter_conflict || reloads_worktree) && result.as_ref().is_ok_and(|res| res.success) {
            self.async_git.pending_buffer_reload = true;
        }
        self.finish_simple_git_op_in_repo(
            Some(&repo_root),
            &cmd_summary,
            success_notice,
            label,
            backup_ref.as_deref(),
            started,
            result,
        )
    }

    fn finish_branch_delete(
        &mut self,
        branch: &str,
        force: bool,
        started: Instant,
        result: Result<GitOpResult, String>,
    ) -> AsyncGitPollResult {
        let ok_msg = if force {
            tr_args(
                "git-branch-deleted-force",
                &[("name", ArgValue::Str(branch))],
            )
        } else {
            tr_args("git-branch-deleted", &[("name", ArgValue::Str(branch))])
        };
        let fail_label = tr("git-branch-delete-failed");
        let cmd_summary = format!(
            "git branch {} {branch}",
            if force { "-D" } else { "-d" }
        );
        self.finish_simple_git_op(&cmd_summary, ok_msg, &fail_label, None, started, result)
    }

    fn finish_diff_extras(
        &mut self,
        key: super::DiffExtrasKey,
        extras: crate::workbench_app::git::exec_worker::DiffExtraPayloads,
    ) -> AsyncGitPollResult {
        if self.async_git.diff_extras_in_flight.as_ref() == Some(&key) {
            self.async_git.diff_extras_in_flight = None;
        }
        if key.snapshot_seq == self.diff_snapshot_seq {
            let is_conflict = key.is_conflict;
            self.async_git.diff_extras_cache = Some((key, extras));
            if is_conflict {
                self.sync_active_merge_session();
            }
            AsyncGitPollResult {
                changed: true,
                refresh_panel: false,
            }
        } else {
            AsyncGitPollResult::default()
        }
    }

    fn finish_simple_git_op(
        &mut self,
        console_label: &str,
        success_notice: String,
        fallback_err_label: &str,
        backup_ref: Option<&str>,
        started: Instant,
        result: Result<GitOpResult, String>,
    ) -> AsyncGitPollResult {
        self.finish_simple_git_op_in_repo(
            None,
            console_label,
            success_notice,
            fallback_err_label,
            backup_ref,
            started,
            result,
        )
    }

    #[allow(clippy::too_many_arguments, reason = "Shares console/toast completion logic across single- and multi-repo ops")]
    fn finish_simple_git_op_in_repo(
        &mut self,
        repo_root: Option<&std::path::Path>,
        console_label: &str,
        success_notice: String,
        fallback_err_label: &str,
        backup_ref: Option<&str>,
        started: Instant,
        result: Result<GitOpResult, String>,
    ) -> AsyncGitPollResult {
        match result {
            Ok(res) => {
                let snippet = super::super::console_log::trim_console_snippet(
                    &res.stdout,
                    &res.stderr_redacted,
                );
                self.record_git_console_in_repo(repo_root, console_label, started, res.exit_code, &snippet);
                self.spawn_log_reload_async();
                if res.success {
                    self.last_error = None;
                    if !success_notice.is_empty() {
                        self.async_git.pending_notices.push_back(success_notice.clone());
                        self.async_git.pending_toasts.push_back((ToastSeverity::Success, success_notice));
                    }
                } else {
                    let suffix = backup_ref
                        .map(|r| tr_args("git-backup-ref-suffix", &[("ref", ArgValue::Str(r))]))
                        .unwrap_or_default();
                    let label_text = tr(fallback_err_label);
                    let msg = if res.stderr_redacted.is_empty() {
                        tr_args(
                            "git-op-failed-plain",
                            &[
                                ("label", ArgValue::Str(&label_text)),
                                ("suffix", ArgValue::Str(&suffix)),
                            ],
                        )
                    } else {
                        tr_args(
                            "git-op-failed-stderr",
                            &[
                                ("label", ArgValue::Str(&label_text)),
                                ("stderr", ArgValue::Str(&res.stderr_redacted)),
                                ("suffix", ArgValue::Str(&suffix)),
                            ],
                        )
                    };
                    self.last_error = Some(msg.clone());
                    self.async_git.pending_notices.push_back(msg.clone());
                    self.async_git.pending_toasts.push_back((ToastSeverity::Error, msg));
                }
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: true,
                }
            }
            Err(msg) => {
                self.record_git_console_in_repo(repo_root, console_label, started, None, &msg);
                self.last_error = Some(msg.clone());
                self.async_git.pending_notices.push_back(msg.clone());
                self.async_git.pending_toasts.push_back((ToastSeverity::Error, msg));
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: false,
                }
            }
        }
    }

    fn finish_branch_merge(
        &mut self,
        source: &str,
        started: Instant,
        result: Result<GitOpResult, String>,
    ) -> AsyncGitPollResult {
        let cmd_summary = format!("git merge --no-edit {source}");
        match result {
            Ok(res) => {
                let snippet = super::super::console_log::trim_console_snippet(
                    &res.stdout,
                    &res.stderr_redacted,
                );
                self.record_git_console(&cmd_summary, started, res.exit_code, &snippet);
                self.spawn_log_reload_async();
                if res.success {
                    let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
                    let msg = if stdout.contains("Already up to date") {
                        tr("git-merge-up-to-date")
                    } else if stdout.is_empty() {
                        tr_args("git-merge-branch-done", &[("name", ArgValue::Str(source))])
                    } else {
                        tr_args(
                            "git-merge-done-detail",
                            &[("detail", ArgValue::Str(&stdout))],
                        )
                    };
                    self.async_git.pending_notices.push_back(msg);
                } else if output_mentions_conflict(&res.stderr_redacted, &String::from_utf8_lossy(&res.stdout)) {
                    self.async_git.pending_notices.push_back(tr_args(
                        "git-merge-conflicts",
                        &[("count", ArgValue::Int(1))],
                    ));
                } else {
                    let msg = if res.stderr_redacted.is_empty() {
                        tr("git-merge-failed")
                    } else {
                        tr_args(
                            "git-merge-failed-stderr",
                            &[("stderr", ArgValue::Str(&res.stderr_redacted))],
                        )
                    };
                    self.last_error = Some(msg.clone());
                    self.async_git.pending_notices.push_back(msg);
                }
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: true,
                }
            }
            Err(msg) => {
                self.record_git_console(&cmd_summary, started, None, &msg);
                self.last_error = Some(msg.clone());
                self.async_git.pending_notices.push_back(msg);
                AsyncGitPollResult {
                    changed: true,
                    refresh_panel: false,
                }
            }
        }
    }
}

fn output_mentions_conflict(stderr: &str, stdout: &str) -> bool {
    let mentions = |text: &str| {
        let upper = text.to_ascii_uppercase();
        upper.contains("CONFLICT") || (upper.contains("MERGE") && upper.contains("UNMERGED"))
    };
    mentions(stderr) || mentions(stdout)
}
