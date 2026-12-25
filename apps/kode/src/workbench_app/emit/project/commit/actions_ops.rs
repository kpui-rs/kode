// @author kongweiguang
#![deny(unsafe_code)]

//! Real Git and filesystem executors for Wave E Commit panel actions.

use std::path::Path;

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

/// Executes `git pull --rebase` or `git pull --no-rebase` and reports real failures.
pub(super) fn run_diverged_git_action(
    state: &mut WorkbenchState,
    args: &[&str],
    op_label: &str,
    ok_notice: &str,
) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (ok, stderr) = controller.run_commit_git_op(args)?;
    controller.refresh_git_state();
    drop(controller);
    refresh_undo_snapshot(state);
    if !ok {
        return Err(format_git_err(op_label, &stderr));
    }
    state.shell.update_prompt = None;
    state.shell.notice = Some(ok_notice.to_owned());
    Ok(())
}

/// Executes a guarded `git push --force-with-lease <remote> <branch>` after explicit user action.
pub(super) fn run_force_with_lease_push(state: &mut WorkbenchState) -> Result<(), String> {
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (remote, branch) = controller.resolve_commit_push_target()?;
    let (ok, stderr) =
        controller.run_commit_git_op(&["push", "--force-with-lease", &remote, &branch])?;
    controller.refresh_git_state();
    drop(controller);
    refresh_undo_snapshot(state);
    if !ok {
        return Err(format_git_err(&format!("安全强推 ({remote}/{branch})"), &stderr));
    }
    state.shell.update_prompt = None;
    state.shell.notice = Some(format!("已安全强推至 {remote}/{branch} (--force-with-lease)"));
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
            let (ok, stderr) = controller.run_commit_git_op(&["reset", "--soft", "HEAD~1"])?;
            controller.refresh_git_state();
            drop(controller);
            refresh_undo_snapshot(state);
            if !ok {
                return Err(format_git_err("软撤销最近提交", &stderr));
            }
            state.shell.notice = Some("已软撤销最近提交 (git reset --soft HEAD~1)".to_owned());
            Ok(())
        }
    }
}

/// Deletes `HEAD` ref to unwind a verified root commit (refuses commits that have a parent).
pub(super) fn confirm_undo_root_commit(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_composer.undo_root_confirm_open = false;
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let (has_head, _) = controller.run_commit_git_op(&["rev-parse", "--verify", "HEAD"])?;
    if !has_head {
        return Err("当前分支尚无提交，无法回退根提交".to_owned());
    }
    let (has_parent, _) = controller.run_commit_git_op(&["rev-parse", "--verify", "HEAD~1"])?;
    if has_parent {
        return Err("HEAD 存在父提交，请使用软撤销而不是删除 HEAD 引用".to_owned());
    }
    let (ok, stderr) = controller.run_commit_git_op(&["update-ref", "-d", "HEAD"])?;
    controller.refresh_git_state();
    drop(controller);
    refresh_undo_snapshot(state);
    if !ok {
        return Err(format_git_err("回退根提交", &stderr));
    }
    state.shell.notice = Some("已回退根提交至 unborn 分支".to_owned());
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
                let mut args = vec!["push"];
                if set_upstream {
                    args.push("-u");
                }
                if force_with_lease {
                    args.push("--force-with-lease");
                }
                args.push(remote.as_str());
                args.push(refspec.as_str());
                let (ok, stderr) = controller.run_commit_git_op(&args)?;
                if !ok {
                    controller.refresh_git_state();
                    drop(controller);
                    refresh_undo_snapshot(state);
                    return Err(format_git_err(&format!("推送 {}", preview.label), &stderr));
                }
                pushed_count += preview.commits.len();
            }
        }
    }
    controller.refresh_git_state();
    drop(controller);
    refresh_undo_snapshot(state);
    state.shell.notice = Some(format!("已推送 {pushed_count} 个提交"));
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
    let worktree_dir = controller
        .commit_git_worktree_dir()
        .ok_or_else(|| "Git repository is unavailable".to_owned())?;
    let gitignore_path = worktree_dir.join(Path::new(".gitignore"));
    let existing = match std::fs::read_to_string(&gitignore_path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(format!("读取 .gitignore 失败: {err}")),
    };
    let anchored = format!("/{normalized}");
    let already_present = existing.lines().any(|line| {
        let trimmed = line.trim_end_matches('\r');
        trimmed == normalized || trimmed == anchored
    });
    if already_present {
        controller.refresh_git_state();
        drop(controller);
        refresh_undo_snapshot(state);
        state.shell.notice = Some(format!(".gitignore 已包含: {normalized}"));
        return Ok(());
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(&normalized);
    updated.push('\n');
    std::fs::write(&gitignore_path, updated)
        .map_err(|err| format!("写入 .gitignore 失败: {err}"))?;
    controller.refresh_git_state();
    drop(controller);
    refresh_undo_snapshot(state);
    state.shell.notice = Some(format!("已加入 .gitignore: {normalized}"));
    Ok(())
}

fn format_git_err(label: &str, stderr: &str) -> String {
    if stderr.is_empty() {
        format!("{label}失败")
    } else {
        format!("{label}失败: {stderr}")
    }
}
