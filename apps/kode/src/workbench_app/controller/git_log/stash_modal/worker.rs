// @author kongweiguang
#![deny(unsafe_code)]

//! Background worker execution and outcome projection for Git Stash / Unstash modal operations.

use std::path::{Path, PathBuf};
use std::time::Instant;

use kode_core::i18n::ArgValue;
use kode_git::{
    GitCliRepo, GitError, StashEntry, StashPopOutcome, list_stashes, stash_apply, stash_drop,
    stash_pop, stash_push,
};

use super::super::GitLogController;
use super::super::async_git::{AsyncGitEvent, AsyncGitPollResult, AsyncGitState};
use crate::workbench_app::emit::bottom::git_log::log_models::{StashDialogMode, StashPreviewState};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::services::notifications::ToastSeverity;

/// Typed background stash operation executed off the UI thread.
#[derive(Clone, Debug)]
pub(in crate::workbench_app::controller::git_log) enum StashOpKind {
    Push {
        message: String,
        include_untracked: bool,
    },
    Apply {
        index: usize,
        selector: String,
    },
    Pop {
        index: usize,
        selector: String,
    },
    PopLatest,
    Drop {
        index: usize,
        selector: String,
    },
}

/// Completed background stash mutation delivered over `AsyncGitEvent::StashOp`.
#[derive(Debug)]
pub(super) enum StashOpOutcome {
    Pushed {
        message: String,
        no_changes: bool,
    },
    Applied {
        selector: String,
        outcome: StashPopOutcome,
        popped: bool,
    },
    Dropped {
        selector: String,
    },
    Empty,
    Failed {
        label: String,
        err: String,
    },
}

/// Payload sent back to the UI thread when one background stash job completes.
#[derive(Debug)]
pub(in crate::workbench_app::controller::git_log) struct StashOpPayload {
    pub(super) repo_root: PathBuf,
    pub(super) console_label: String,
    pub(super) started: Instant,
    pub(super) outcome: StashOpOutcome,
    pub(super) refreshed_entries: Option<Vec<StashEntry>>,
}

struct ClassifiedOutcome {
    exit_code: Option<i32>,
    stderr: String,
    console_output: String,
    notice: String,
    toast_severity: ToastSeverity,
    reload_buffers: bool,
    refresh_panel: bool,
}

impl GitLogController {
    pub(super) fn spawn_stash_op(
        &mut self,
        repo_root: PathBuf,
        kind: StashOpKind,
        console_label: &'static str,
    ) -> Result<(), String> {
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        let cmd_summary = format_stash_summary(&kind, console_label);
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let spawn = std::thread::Builder::new()
            .name("kode-git-stash".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let (outcome, refreshed_entries) = execute_stash_op(&repo_root, kind);
                AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::StashOp(Box::new(StashOpPayload {
                        repo_root,
                        console_label: cmd_summary,
                        started,
                        outcome,
                        refreshed_entries,
                    })),
                );
            });
        if let Err(err) = spawn {
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
            return Err(format!("failed to spawn stash worker: {err}"));
        }
        Ok(())
    }

    /// Applies one completed background stash job and schedules Git Log, Commit tree, and buffer reloads.
    pub(in crate::workbench_app::controller::git_log) fn finish_stash_op(
        &mut self,
        payload: StashOpPayload,
    ) -> AsyncGitPollResult {
        let classified = classify_stash_outcome(payload.outcome);
        self.record_git_console_in_repo(
            Some(&payload.repo_root),
            &payload.console_label,
            payload.started,
            classified.exit_code,
            &classified.console_output,
        );
        self.last_error = (classified.exit_code != Some(0)).then(|| classified.notice.clone());
        let reload_preview = self.refresh_open_unstash_list(
            &payload.repo_root,
            payload.refreshed_entries,
            &classified,
        );
        if reload_preview {
            self.request_selected_stash_preview();
        }
        self.async_git
            .pending_toasts
            .push_back((classified.toast_severity, classified.notice.clone()));
        self.async_git.pending_notices.push_back(classified.notice);
        if classified.reload_buffers {
            self.async_git.pending_buffer_reload = true;
        }
        if classified.refresh_panel {
            self.spawn_log_reload_async();
        }
        AsyncGitPollResult {
            changed: true,
            refresh_panel: classified.refresh_panel,
        }
    }

    fn refresh_open_unstash_list(
        &mut self,
        repo_root: &Path,
        refreshed_entries: Option<Vec<StashEntry>>,
        classified: &ClassifiedOutcome,
    ) -> bool {
        if let Some(entries) = refreshed_entries
            && let Some(modal) = self.w9.stash_modal.as_mut()
            && modal.repo_root == repo_root
            && let StashDialogMode::Unstash {
                entries: dst,
                selected_index,
                error,
                preview,
                preview_req_gen,
                confirm_drop_selector,
            } = &mut modal.mode
        {
            let prev_len = dst.len();
            let prev_selector = dst.get(*selected_index).map(|e| e.selector.clone());
            *dst = entries;
            *selected_index = (*selected_index).min(dst.len().saturating_sub(1));
            *confirm_drop_selector = None;
            *error = (classified.exit_code != Some(0))
                .then(|| classified.stderr.clone())
                .filter(|s| !s.is_empty());
            let new_selector = dst.get(*selected_index).map(|e| e.selector.clone());
            if new_selector.is_none() {
                *preview_req_gen = preview_req_gen.saturating_add(1);
                *preview = StashPreviewState::Idle;
                return false;
            }
            return new_selector != prev_selector || dst.len() != prev_len;
        }
        false
    }
}

fn classify_stash_outcome(outcome: StashOpOutcome) -> ClassifiedOutcome {
    match outcome {
        StashOpOutcome::Pushed {
            message,
            no_changes,
        } => {
            if no_changes {
                let notice = tr("git-stash-no-changes");
                ClassifiedOutcome {
                    exit_code: Some(0),
                    stderr: String::new(),
                    console_output: notice.clone(),
                    notice,
                    toast_severity: ToastSeverity::Info,
                    reload_buffers: false,
                    refresh_panel: false,
                }
            } else {
                let notice = if message.trim().is_empty() {
                    tr("git-stash-saved")
                } else {
                    tr_args(
                        "git-stash-saved-msg",
                        &[("message", ArgValue::Str(message.trim()))],
                    )
                };
                ClassifiedOutcome {
                    exit_code: Some(0),
                    stderr: String::new(),
                    console_output: notice.clone(),
                    notice,
                    toast_severity: ToastSeverity::Success,
                    reload_buffers: true,
                    refresh_panel: true,
                }
            }
        }
        StashOpOutcome::Applied {
            selector,
            outcome,
            popped,
        } => classify_apply_outcome(&selector, outcome, popped),
        StashOpOutcome::Dropped { selector } => {
            let notice = tr_args(
                "git-stash-dropped-sel",
                &[("selector", ArgValue::Str(&selector))],
            );
            ClassifiedOutcome {
                exit_code: Some(0),
                stderr: String::new(),
                console_output: notice.clone(),
                notice,
                toast_severity: ToastSeverity::Success,
                reload_buffers: false,
                refresh_panel: true,
            }
        }
        StashOpOutcome::Empty => {
            let notice = tr("git-stash-empty");
            ClassifiedOutcome {
                exit_code: Some(0),
                stderr: String::new(),
                console_output: notice.clone(),
                notice,
                toast_severity: ToastSeverity::Info,
                reload_buffers: false,
                refresh_panel: false,
            }
        }
        StashOpOutcome::Failed { label, err } => ClassifiedOutcome {
            exit_code: Some(1),
            console_output: err.clone(),
            stderr: err,
            notice: label,
            toast_severity: ToastSeverity::Error,
            reload_buffers: false,
            refresh_panel: false,
        },
    }
}

fn classify_apply_outcome(
    selector: &str,
    outcome: StashPopOutcome,
    popped: bool,
) -> ClassifiedOutcome {
    match outcome {
        StashPopOutcome::Applied => {
            let key = if popped {
                "git-stash-popped-sel"
            } else {
                "git-stash-applied-sel"
            };
            let notice = tr_args(key, &[("selector", ArgValue::Str(selector))]);
            ClassifiedOutcome {
                exit_code: Some(0),
                stderr: String::new(),
                console_output: notice.clone(),
                notice,
                toast_severity: ToastSeverity::Success,
                reload_buffers: true,
                refresh_panel: true,
            }
        }
        StashPopOutcome::DirtyPreflightBlocked { overlapping_paths } => {
            let paths = overlapping_paths.join(", ");
            let msg = tr_args("git-stash-blocked", &[("paths", ArgValue::Str(&paths))]);
            ClassifiedOutcome {
                exit_code: Some(1),
                console_output: msg.clone(),
                stderr: msg.clone(),
                notice: msg,
                toast_severity: ToastSeverity::Warning,
                reload_buffers: false,
                refresh_panel: false,
            }
        }
        StashPopOutcome::ConflictPreservedStash { conflict_paths, .. } => {
            let paths = conflict_paths.join(", ");
            let msg = tr_args("git-stash-conflict", &[("paths", ArgValue::Str(&paths))]);
            ClassifiedOutcome {
                exit_code: Some(1),
                console_output: msg.clone(),
                stderr: msg.clone(),
                notice: msg,
                toast_severity: ToastSeverity::Warning,
                reload_buffers: true,
                refresh_panel: true,
            }
        }
    }
}

fn execute_stash_op(
    repo_root: &Path,
    kind: StashOpKind,
) -> (StashOpOutcome, Option<Vec<StashEntry>>) {
    let repo = match GitCliRepo::open(repo_root) {
        Ok(repo) => repo,
        Err(err) => {
            let text = err.to_string();
            return (
                StashOpOutcome::Failed {
                    label: tr_args("git-stash-failed", &[("err", ArgValue::Str(&text))]),
                    err: text,
                },
                None,
            );
        }
    };
    let outcome = match kind {
        StashOpKind::Push {
            message,
            include_untracked,
        } => match stash_push(&repo, &message, include_untracked) {
            Ok(stdout) => StashOpOutcome::Pushed {
                message,
                no_changes: stdout.to_ascii_lowercase().contains("no local changes"),
            },
            Err(err) => failed_stash("git-stash-failed", None, err),
        },
        StashOpKind::Apply { index, selector } => match stash_apply(&repo, index) {
            Ok(outcome) => StashOpOutcome::Applied {
                selector,
                outcome,
                popped: false,
            },
            Err(err) => failed_stash("git-stash-apply-failed", Some(&selector), err),
        },
        StashOpKind::Pop { index, selector } => match stash_pop(&repo, index) {
            Ok(outcome) => StashOpOutcome::Applied {
                selector,
                outcome,
                popped: true,
            },
            Err(err) => failed_stash("git-stash-pop-failed", Some(&selector), err),
        },
        StashOpKind::PopLatest => match list_stashes(&repo) {
            Ok(entries) => match entries.first() {
                None => StashOpOutcome::Empty,
                Some(top) => {
                    let selector = top.selector.clone();
                    match stash_pop(&repo, top.index) {
                        Ok(outcome) => StashOpOutcome::Applied {
                            selector,
                            outcome,
                            popped: true,
                        },
                        Err(err) => failed_stash("git-stash-pop-failed", Some(&selector), err),
                    }
                }
            },
            Err(err) => failed_stash("git-stash-failed", None, err),
        },
        StashOpKind::Drop { index, selector } => match stash_drop(&repo, index) {
            Ok(()) => StashOpOutcome::Dropped { selector },
            Err(err) => failed_stash("git-stash-drop-failed", Some(&selector), err),
        },
    };
    let refreshed = list_stashes(&repo).ok();
    (outcome, refreshed)
}

fn failed_stash(key: &str, selector: Option<&str>, err: GitError) -> StashOpOutcome {
    let text = err.to_string();
    let label = match selector {
        Some(sel) => tr_args(key, &[("selector", ArgValue::Str(sel)), ("err", ArgValue::Str(&text))]),
        None => tr_args(key, &[("err", ArgValue::Str(&text))]),
    };
    StashOpOutcome::Failed { label, err: text }
}

fn format_stash_summary(kind: &StashOpKind, fallback: &str) -> String {
    let mut args = vec!["stash".to_owned()];
    match kind {
        StashOpKind::Push {
            message,
            include_untracked,
        } => {
            args.push("push".to_owned());
            if *include_untracked {
                args.push("-u".to_owned());
            }
            if !message.trim().is_empty() {
                args.push("-m".to_owned());
                args.push(message.trim().to_owned());
            }
        }
        StashOpKind::Apply { selector, .. } => {
            args.push("apply".to_owned());
            args.push(selector.clone());
        }
        StashOpKind::Pop { selector, .. } => {
            args.push("pop".to_owned());
            args.push(selector.clone());
        }
        StashOpKind::PopLatest => args.push("pop".to_owned()),
        StashOpKind::Drop { selector, .. } => {
            args.push("drop".to_owned());
            args.push(selector.clone());
        }
    }
    let summary = super::super::console_log::format_git_command_summary(&args);
    if summary == "git" {
        fallback.to_owned()
    } else {
        summary
    }
}
