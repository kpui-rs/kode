// @author kongweiguang

//! Applies completed branch operations to shell state and synchronizes editor/Git views.

mod io;

use kode_core::i18n::ArgValue;

use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{WorkbenchState, feedback};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{ActiveInput, PopupKind, UpdatePromptState};

use super::types::{BranchOpKind, BranchOpResult, BranchOpResultRecord, BranchRetry};
use super::ui::{BranchFlowErrorUi, CheckoutPromptUi};

/// Drains completed branch operations and mirrors the active operation into shell state.
pub(crate) fn apply_pending_branch_flow(state: &mut WorkbenchState) -> bool {
    let (active, list_refreshing, results) = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        controller.poll_branch_list_refresh();
        let active = controller.git_log.active_branch_op_snapshot();
        let list_refreshing = controller.git_log.is_branch_list_refreshing();
        let results = controller.git_log.take_branch_op_results();
        (active, list_refreshing, results)
    };
    let mut changed = false;
    if state.shell.branch_flow.active != active {
        state.shell.branch_flow.active = active;
        changed = true;
    }
    if state.shell.branch_flow.list_refreshing != list_refreshing {
        state.shell.branch_flow.list_refreshing = list_refreshing;
        changed = true;
    }
    for record in results {
        apply_branch_record(state, record);
        changed = true;
    }
    let branch_drifted = sync_external_branch_drift(state);
    let w23_changed = super::w23_safety::poll_w23_safety(state);
    changed || branch_drifted || w23_changed
}

/// Schedules periodic background snapshots and resyncs views when an external branch switch occurs.
fn sync_external_branch_drift(state: &mut WorkbenchState) -> bool {
    let (request_refresh, branch_changed) = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        let repo_available = controller.git.repo().is_some();
        let git_updating = controller.git.is_updating();
        let label = repo_available.then(|| controller.git.branch().to_owned());
        let (request, drifted) = controller.git_log_mut().poll_external_branch_drift(
            label,
            repo_available,
            git_updating,
        );
        if request {
            let wake = controller.wake.clone();
            let _ = controller.git.request_async_refresh(move || {
                if let Some(handle) = wake.as_ref() {
                    handle.notify();
                }
            });
        }
        (request, drifted)
    };
    let _ = request_refresh;
    if branch_changed {
        if let Ok(mut controller) = state.controller.try_borrow_mut() {
            controller.sync_after_branch_worktree_change();
        }
        return true;
    }
    false
}

/// Continues a "Commit First" checkout once the background commit succeeds.
pub(crate) fn resume_checkout_after_commit(state: &mut WorkbenchState) -> bool {
    let committed = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        controller.git_log.take_commit_succeeded()
    };
    if !committed {
        return false;
    }
    let Some(target) = state.shell.branch_flow.pending_after_commit.clone() else {
        return false;
    };
    if state.shell.branch_flow.is_busy() {
        return false;
    }
    state.shell.branch_flow.pending_after_commit = None;
    state.shell.branch_flow.clear_prompt_and_error();
    let label = BranchOpKind::Checkout.label();
    let started = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        controller.begin_checkout_flow(&target)
    };
    match started {
        Ok(()) => {
            let active = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|controller| controller.git_log().active_branch_op_snapshot());
            state.shell.branch_flow.active = active;
            state.shell.notice = Some(tr_args(
                "git-op-running-bg",
                &[("op", ArgValue::Str(&label))],
            ));
        }
        Err(message) => record_error(state, message, Some(BranchRetry::Checkout { target })),
    }
    true
}

/// Applies one completed branch operation record to shell notices, prompts, and sync.
#[allow(
    clippy::too_many_lines,
    reason = "One exhaustive result dispatcher keeps all branch outcomes visible in one place"
)]
fn apply_branch_record(state: &mut WorkbenchState, record: BranchOpResultRecord) {
    let result = record.result.clone();
    let op_target = record.target.clone();
    let repo_root = record.repo_root.clone();
    state.shell.branch_flow.last_op = Some(record);
    match result {
        BranchOpResult::ListRefreshed { branch_count: _ } => {}
        BranchOpResult::CheckedOut {
            full_ref,
            name,
            upstream,
        } => {
            state.shell.close_popup();
            state.shell.branch_flow.clear_prompt_and_error();
            reset_new_branch_form(state);
            let base = tr_args("git-branch-switched", &[("name", ArgValue::Str(&name))]);
            log_branch_console(state, &repo_root, &format!("git checkout {name}"), Some(0), "");
            let notice = with_tracking_suffix(base, upstream.as_deref());
            push_branch_toast(state, ToastSeverity::Success, &notice);
            state.shell.notice = Some(notice);
            remember_recent_branch(state, &full_ref);
            note_branch_transition(state, &name);
            sync_worktree_change(state);
        }
        BranchOpResult::DecisionRequired {
            target,
            display_name,
            would_overwrite,
            dirty_buffers,
            git_detail,
            can_stash,
            remote_tracking,
        } => {
            state.shell.branch_flow.prompt = Some(CheckoutPromptUi {
                target_ref: target,
                target_name: display_name,
                would_overwrite,
                dirty_buffers,
                git_detail,
                can_stash,
                remote_tracking,
            });
            state.shell.branch_flow.error = None;
            state.shell.open_popup = Some(PopupKind::Branch);
            state.shell.notice = None;
        }
        BranchOpResult::StashSwitched {
            target,
            name,
            stash_saved,
            stash_message: _,
            upstream,
        } => {
            state.shell.close_popup();
            state.shell.branch_flow.clear_prompt_and_error();
            reset_new_branch_form(state);
            let mut base = tr_args("git-branch-switched", &[("name", ArgValue::Str(&name))]);
            if stash_saved {
                log_branch_console(state, &repo_root, "git stash push", Some(0), "saved");
                base = format!("{base}; {}", tr("git-stash-saved"));
            }
            log_branch_console(state, &repo_root, &format!("git checkout {name}"), Some(0), "");
            let notice = with_tracking_suffix(base, upstream.as_deref());
            push_branch_toast(state, ToastSeverity::Success, &notice);
            state.shell.notice = Some(notice);
            remember_recent_branch(state, &target);
            note_branch_transition(state, &name);
            sync_worktree_change(state);
        }
        BranchOpResult::Created {
            name,
            full_ref,
            checked_out,
            upstream,
        } => {
            state.shell.close_popup();
            state.shell.branch_flow.clear_prompt_and_error();
            reset_new_branch_form(state);
            let base = if checked_out {
                tr_args(
                    "git-branch-created-switched",
                    &[("name", ArgValue::Str(&name))],
                )
            } else {
                tr_args("git-branch-created", &[("name", ArgValue::Str(&name))])
            };
            let cmd = if checked_out { format!("git checkout -b {name}") } else { format!("git branch {name}") };
            log_branch_console(state, &repo_root, &cmd, Some(0), "");
            let notice = with_tracking_suffix(base, upstream.as_deref());
            push_branch_toast(state, ToastSeverity::Success, &notice);
            state.shell.notice = Some(notice);
            if checked_out {
                remember_recent_branch(state, &full_ref);
                note_branch_transition(state, &name);
                sync_worktree_change(state);
            } else {
                sync_remote_ref_change(state);
            }
        }
        BranchOpResult::BranchAlreadyExists { name, full_ref: _ } => {
            state.shell.new_branch_open = true;
            state.shell.active_input = ActiveInput::NewBranch;
            state.shell.open_popup = Some(PopupKind::Branch);
            state.shell.notice = None;
            state.shell.new_branch_error = Some(format!(
                "Branch '{name}' already exists; switch to it from the list" // I18N-ALLOW: pending shared FTL key
            ));
            sync_remote_ref_change(state);
        }
        BranchOpResult::Fetched { output } => {
            state.shell.branch_flow.error = None;
            log_branch_console(state, &repo_root, "git fetch --prune", Some(0), &output);
            let base = tr("git-fetch-done");
            let notice = match output.lines().next() {
                Some(line) if !line.trim().is_empty() => format!("{base}: {}", line.trim()),
                _ => base,
            };
            push_branch_toast(state, ToastSeverity::Success, &notice);
            state.shell.notice = Some(notice);
            sync_remote_ref_change(state);
        }
        BranchOpResult::UpdatedUpToDate => {
            state.shell.update_prompt = None;
            state.shell.branch_flow.error = None;
            log_branch_console(state, &repo_root, "git pull --ff-only", Some(0), "Already up to date");
            let notice = tr("git-update-up-to-date");
            push_branch_toast(state, ToastSeverity::Success, &notice);
            state.shell.notice = Some(notice);
            sync_remote_ref_change(state);
        }
        BranchOpResult::UpdatedFastForwarded { from: _, to } => {
            state.shell.update_prompt = None;
            state.shell.branch_flow.error = None;
            let short = to.as_str().get(..7).unwrap_or(to.as_str());
            log_branch_console(state, &repo_root, "git pull --ff-only", Some(0), &format!("Fast-forward {short}"));
            let notice = tr_args("git-update-ff", &[("short", ArgValue::Str(short))]);
            push_branch_toast(state, ToastSeverity::Success, &notice);
            state.shell.notice = Some(notice);
            sync_worktree_change(state);
        }
        BranchOpResult::UpdatedDiverged {
            ahead,
            behind,
            detail,
        } => {
            let message = format!("ahead {ahead}, behind {behind}; {detail}");
            log_branch_console(state, &repo_root, "git pull --ff-only", Some(1), &message);
            state.shell.update_prompt = Some(UpdatePromptState {
                title: "git-update-diverged-title",
                message: message.clone(),
            });
            state.shell.branch_flow.error = None;
            let notice = tr_args("git-update-diverged-notice", &[("message", ArgValue::Str(&message))]);
            push_branch_toast(state, ToastSeverity::Warning, &notice);
            state.shell.notice = Some(notice);
            sync_remote_ref_change(state);
        }
        BranchOpResult::UpdatedNoUpstream { detail } => {
            log_branch_console(state, &repo_root, "git pull --ff-only", Some(1), &detail);
            state.shell.update_prompt = Some(UpdatePromptState {
                title: "git-update-no-upstream-title",
                message: detail.clone(),
            });
            state.shell.branch_flow.error = None;
            let notice = tr_args("git-update-failed", &[("message", ArgValue::Str(&detail))]);
            push_branch_toast(state, ToastSeverity::Warning, &notice);
            state.shell.notice = Some(notice);
        }
        BranchOpResult::PushPreviewReady(plan) => {
            state.shell.outgoing_push_previews = vec![plan.preview.clone()];
            state.shell.push_preview_open = true;
            state.shell.branch_flow.push_plan = Some(plan);
            state.shell.branch_flow.error = None;
            state.shell.close_popup();
        }
        BranchOpResult::Pushed {
            oid,
            remote,
            branch,
            set_upstream,
            upstream_configured,
        } => {
            state.shell.push_preview_open = false;
            state.shell.outgoing_push_previews.clear();
            state.shell.branch_flow.push_plan = None;
            state.shell.branch_flow.error = None;
            state.shell.pending_push_retry = None;
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            log_branch_console(state, &repo_root, &format!("git push {remote} {branch}"), Some(0), short);
            let mut notice = tr_args(
                "git-pushed-ref",
                &[
                    ("short", ArgValue::Str(short)),
                    ("branch", ArgValue::Str(&branch)),
                ],
            );
            if set_upstream && !upstream_configured {
                notice.push_str(" (upstream was not configured)"); // I18N-ALLOW: pending shared FTL key
            }
            push_branch_toast(state, ToastSeverity::Success, &notice);
            state.shell.notice = Some(notice);
            sync_remote_ref_change(state);
        }
        BranchOpResult::PushRejected {
            oid: _,
            remote,
            branch,
            reason,
            retry,
        } => {
            log_branch_console(state, &repo_root, &format!("git push {remote} {branch}"), Some(1), &reason);
            let message = tr_args("git-push-rejected", &[("reason", ArgValue::Str(&reason))]);
            let notice = tr_args(
                "git-push-rejected-no-force",
                &[("reason", ArgValue::Str(&reason))],
            );
            state.shell.branch_flow.error = Some(BranchFlowErrorUi {
                message,
                retry: Some(BranchRetry::PushConfirm(retry)),
            });
            push_branch_toast(state, ToastSeverity::Error, &notice);
            state.shell.notice = Some(notice);
        }
        BranchOpResult::PushFailed {
            oid: _,
            remote,
            branch,
            reason,
            retry,
        } => {
            log_branch_console(state, &repo_root, &format!("git push {remote} {branch}"), Some(1), &reason);
            let message = tr_args("git-push-failed", &[("reason", ArgValue::Str(&reason))]);
            state.shell.branch_flow.error = Some(BranchFlowErrorUi {
                message: message.clone(),
                retry: Some(BranchRetry::PushConfirm(retry)),
            });
            push_branch_toast(state, ToastSeverity::Error, &message);
            state.shell.notice = Some(message);
        }
        BranchOpResult::Failed {
            kind,
            message,
            retry,
        } => {
            log_branch_console(state, &repo_root, &format!("git {} {op_target}", kind.label()), Some(1), &message);
            state.shell.branch_flow.prompt = None;
            record_error(state, message, retry);
            if !matches!(kind, BranchOpKind::Push | BranchOpKind::PushPreview)
                || !state.shell.push_preview_open
            {
                state.shell.open_popup = Some(PopupKind::Branch);
            }
        }
        BranchOpResult::Cancelled { kind: _ } => {
            state.shell.branch_flow.prompt = None;
            state.shell.branch_flow.error = None;
            state.shell.notice = Some(tr("git-commit-cancel"));
        }
    }
}

/// Records a completed branch, fetch, pull, or push mutation attributed to `repo_root` in `Git -> Console`.
fn log_branch_console(
    state: &WorkbenchState,
    repo_root: &str,
    cmd: &str,
    exit_code: Option<i32>,
    output: &str,
) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let root_opt = (!repo_root.trim().is_empty()).then(|| std::path::Path::new(repo_root));
        controller.git_log_mut().record_git_console_in_repo(
            root_opt,
            cmd,
            std::time::Instant::now(),
            exit_code,
            output,
        );
    }
}

/// Publishes a bridged toast notification for branch operation outcomes, replacing any active
/// matching in-progress background toast instead of stacking beneath it.
fn push_branch_toast(state: &mut WorkbenchState, severity: ToastSeverity, body: &str) {
    state.shell.notifications.push_bridged_notice_with_key(
        severity,
        body,
        "git-branches",
        Some(crate::workbench_app::services::notifications::GIT_BG_PROGRESS_KEY),
        feedback::current_epoch_ms(),
    );
}

/// Records a localized failure in notice, toast, and popup error block.
fn record_error(state: &mut WorkbenchState, message: String, retry: Option<BranchRetry>) {
    push_branch_toast(state, ToastSeverity::Error, &message);
    state.shell.notice = Some(message.clone());
    state.shell.branch_flow.error = Some(BranchFlowErrorUi { message, retry });
}

/// Clears inline branch-creation form inputs after a successful branch action.
fn reset_new_branch_form(state: &mut WorkbenchState) {
    state.shell.new_branch_name.clear();
    state.shell.new_branch_open = false;
    state.shell.new_branch_error = None;
    state.shell.w6.pending_branch_base = None;
    state.shell.w6.pending_branch_base_repo = None;
}

/// Appends the tracking relationship to a success notice when upstream is configured.
fn with_tracking_suffix(base: String, upstream: Option<&str>) -> String {
    match upstream {
        Some(upstream) => format!("{base} (tracking {upstream})"),
        None => base,
    }
}

/// Promotes a successfully visited local branch to the persistent recent list.
fn remember_recent_branch(state: &mut WorkbenchState, full_ref: &str) {
    let mut prefs = state.shell.w6.branch_prefs.clone();
    prefs.record_recent(full_ref);
    if let Ok(controller) = state.controller.try_borrow()
        && let Some(repo) = controller.git.repo()
    {
        let _ = prefs.save_to_common_dir(repo.common_dir());
    }
    state.shell.w6.branch_prefs = prefs;
}

/// Runs a controller worktree/remote sync closure on the resolved controller.
fn note_branch_transition(state: &WorkbenchState, label: &str) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.note_branch_transition(label);
    }
}

/// Runs a controller worktree/remote sync closure on the resolved controller.
fn sync_worktree_change(state: &WorkbenchState) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.sync_after_branch_worktree_change();
    }
}

/// Runs a controller remote-ref sync closure on the resolved controller.
fn sync_remote_ref_change(state: &WorkbenchState) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.sync_after_branch_remote_ref_change();
    }
}
