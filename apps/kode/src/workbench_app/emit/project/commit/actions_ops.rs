// @author kongweiguang
#![deny(unsafe_code)]

//! Real Git and filesystem executors for Wave E Commit panel actions.

use kode_git::{PushExecutionPlan, PushOutcome, UndoLastCommitPlan, plan_push_execution, plan_undo_last_commit};

use crate::workbench_app::controller::git_commit::quick_ops::AmendDraftState;
use crate::workbench_app::controller::git_commit::{CommitExecution, CommitPushMode};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PendingPushRetry;

/// Refreshes the cached `UndoRepoSnapshot` in `shell.commit_composer` from the live repo.
pub(crate) fn refresh_undo_snapshot(state: &mut WorkbenchState) {
    let snap = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| controller.inspect_undo_last_commit().map(|(_, s)| s));
    state.shell.commit_composer.undo_snapshot = snap;
}

/// Opens the index-vs-worktree Diff viewer for a Commit tree path ID.
pub(super) fn open_commit_file_diff(
    state: &mut WorkbenchState,
    path_id: u64,
) -> Result<(), String> {
    let path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    let Some(rel_path) = path else {
        return Ok(());
    };
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    controller
        .git_log_mut()
        .open_diff_path(&rel_path, kode_git::DiffCompareMode::IndexVsWorktree)?;
    controller.sync_diff_active();
    Ok(())
}

/// Dispatches `git pull --rebase` or `git pull --no-rebase` asynchronously on the worker pool.
pub(super) fn run_diverged_git_action(
    state: &mut WorkbenchState,
    args: &[&str],
    op_label: &str,
    ok_notice: &str,
) -> Result<(), String> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .spawn_commit_git_op(owned, op_label.to_owned(), ok_notice.to_owned())?;
    state.shell.update_prompt = None;
    state.shell.notice = Some(format!("正在后台执行 {op_label}…"));
    Ok(())
}

/// Dispatches a guarded `git push --force-with-lease <remote> <branch>` asynchronously.
pub(super) fn run_force_with_lease_push(state: &mut WorkbenchState) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (remote, branch) = controller.resolve_commit_push_target()?;
    controller.spawn_commit_git_op(
        vec![
            "push".to_owned(),
            "--force-with-lease".to_owned(),
            remote.clone(),
            branch.clone(),
        ],
        format!("安全强推 ({remote}/{branch})"),
        format!("已安全强推至 {remote}/{branch} (--force-with-lease)"),
    )?;
    state.shell.update_prompt = None;
    state.shell.notice = Some(format!("正在安全强推至 {remote}/{branch}…"));
    Ok(())
}

/// Commits only already-staged index content while preserving unstaged worktree edits.
pub(super) fn commit_staged_only(state: &mut WorkbenchState) -> Result<(), String> {
    let composer_text = state.shell.commit_composer.text();
    let message = if !composer_text.is_empty() {
        composer_text.to_owned()
    } else {
        state.shell.commit_message.clone()
    };
    let amend = state.shell.commit_composer.amend;
    let outcome = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .commit_and_optionally_push(&message, amend, CommitPushMode::CommitOnly)?;
    state.shell.commit_prompt = None;
    state.shell.commit_composer.clear_after_commit(&message);
    state.shell.commit_message.clear();
    state.shell.commit_amend = false;
    state.amend_draft = AmendDraftState::default();
    match outcome {
        CommitExecution::Committed { oid, .. } => {
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = None;
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.notice = Some(format!("已仅提交已暂存更改 {short}"));
        }
        CommitExecution::HookModified { oid, warning } => {
            state.shell.pending_push_retry = None;
            state.shell.commit_warning = Some(warning);
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.notice = Some(format!("已提交已暂存更改 {short}（被 Hook 修改）"));
        }
        CommitExecution::CommittedPushPending {
            oid,
            remote,
            branch,
            reason,
            rejected,
        } => {
            state.shell.commit_warning = None;
            state.shell.pending_push_retry = Some(PendingPushRetry {
                oid: oid.as_str().to_owned(),
                remote,
                branch,
                reason: reason.clone(),
                rejected,
            });
            let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
            state.shell.notice = Some(format!("提交 {short} 成功，推送待重试：{reason}"));
        }
    }
    refresh_undo_snapshot(state);
    Ok(())
}

/// Evaluates real repo guards and executes `git reset --soft HEAD~1` (or prompts on root commit).
pub(super) fn undo_last_commit(state: &mut WorkbenchState) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (inputs, snapshot) = controller
        .inspect_undo_last_commit()
        .ok_or_else(|| "Git repository is unavailable".to_owned())?;
    if !controller.commit_repo_op_state().is_normal() {
        drop(controller);
        state.shell.commit_composer.undo_snapshot = Some(snapshot);
        return Err("仓库正在执行变基/合并等操作，无法撤销最近提交".to_owned());
    }
    match plan_undo_last_commit(inputs) {
        UndoLastCommitPlan::Hidden => {
            drop(controller);
            state.shell.commit_composer.undo_snapshot = Some(snapshot);
            Err("当前提交不可撤销（未出生分支或已推送至上游）".to_owned())
        }
        UndoLastCommitPlan::RootCommitDisabled { tooltip } => {
            drop(controller);
            state.shell.commit_composer.undo_snapshot = Some(snapshot);
            state.shell.commit_composer.undo_root_confirm_open = true;
            state.shell.notice = Some(tooltip.to_owned());
            Ok(())
        }
        UndoLastCommitPlan::SoftResetHeadParent { .. } => {
            controller.spawn_commit_git_op(
                vec![
                    "reset".to_owned(),
                    "--soft".to_owned(),
                    "HEAD~1".to_owned(),
                ],
                "软撤销最近提交".to_owned(),
                "已软撤销最近提交 (git reset --soft HEAD~1)".to_owned(),
            )?;
            drop(controller);
            state.shell.notice = Some("正在软撤销最近提交 (git reset --soft HEAD~1)…".to_owned());
            Ok(())
        }
    }
}

/// Deletes `HEAD` ref asynchronously to unwind a verified root commit.
pub(super) fn confirm_undo_root_commit(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_composer.undo_root_confirm_open = false;
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    if !controller.has_head_cached() {
        return Err("当前分支尚无提交，无法回退根提交".to_owned());
    }
    if controller.has_head_parent_cached() {
        return Err("HEAD 存在父提交，请使用软撤销而不是删除 HEAD 引用".to_owned());
    }
    controller.spawn_commit_git_op(
        vec!["update-ref".to_owned(), "-d".to_owned(), "HEAD".to_owned()],
        "回退根提交".to_owned(),
        "已回退根提交至 unborn 分支".to_owned(),
    )?;
    drop(controller);
    state.shell.notice = Some("正在回退根提交…".to_owned());
    Ok(())
}

/// Executes each non-skipped Push Preview plan (or pushes HEAD OID when preview list is empty).
pub(super) fn confirm_push_preview(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.push_preview_open = false;
    let previews = state.shell.outgoing_push_previews.clone();
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    if previews.is_empty() {
        let outcome = controller.push_head_oid()?;
        drop(controller);
        refresh_undo_snapshot(state);
        return match outcome {
            PushOutcome::Pushed { oid, branch, .. } => {
                state.shell.pending_push_retry = None;
                let short = oid.as_str().get(..7).unwrap_or(oid.as_str());
                state.shell.notice = Some(format!("已推送 {short} -> {branch}"));
                Ok(())
            }
            PushOutcome::Rejected { reason, .. } => Err(format!("推送被拒绝: {reason}")),
            PushOutcome::Failed { reason, .. } => Err(format!("推送失败: {reason}")),
            _ => Err("推送返回未知状态".to_owned()),
        };
    }
    let mut pushed_count = 0_usize;
    for preview in &previews {
        match plan_push_execution(preview) {
            PushExecutionPlan::Skip => {}
            PushExecutionPlan::BlockedDiverged => {
                return Err(format!(
                    "仓库 {} 分支 {} 已分叉，请先解决分叉或确认 --force-with-lease",
                    preview.label, preview.local_branch
                ));
            }
            PushExecutionPlan::Push {
                remote,
                refspec,
                set_upstream,
                force_with_lease,
            } => {
                let mut args = vec!["push".to_owned()];
                if set_upstream {
                    args.push("-u".to_owned());
                }
                if force_with_lease {
                    args.push("--force-with-lease".to_owned());
                }
                args.push(remote.clone());
                args.push(refspec.clone());
                let count = preview.commits.len();
                controller.spawn_commit_git_op(
                    args,
                    format!("推送 {}", preview.label),
                    format!("已推送 {count} 个提交至 {}", preview.label),
                )?;
                pushed_count += count;
            }
        }
    }
    drop(controller);
    state.shell.notice = Some(format!("正在后台推送 {pushed_count} 个提交…"));
    Ok(())
}

/// Validates and appends a relative path to `<worktree_dir>/.gitignore` with deduplication.
pub(super) fn append_to_gitignore(
    state: &mut WorkbenchState,
    path_id: u64,
) -> Result<(), String> {
    let raw_path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    let Some(rel_path) = raw_path else {
        return Ok(());
    };
    let normalized = rel_path.replace('\\', "/").trim().to_owned();
    if normalized.is_empty()
        || normalized.starts_with('/')
        || normalized.split('/').any(|seg| seg == "..")
    {
        return Err(format!("非法 .gitignore 路径: {rel_path}"));
    }
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let added = controller.append_to_gitignore_file(&normalized)?;
    controller.refresh_git_state();
    drop(controller);
    refresh_undo_snapshot(state);
    state.shell.notice = Some(if added {
        format!("已加入 .gitignore: {normalized}")
    } else {
        format!(".gitignore 已包含: {normalized}")
    });
    Ok(())
}

