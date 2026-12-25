// @author kongweiguang

//! Race-safe Commit right-click context menu planners, reset guard, and Continue/Abort ops.
//!
//! All subprocess execution is decoupled into `PlannedGitOp` descriptions dispatched
//! non-blockingly by `GitLogController::spawn_menu_op`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_RESET_REF_SEQ: AtomicU64 = AtomicU64::new(1);

use kode_git::{GitCliRepo, RepoOpState, detect_repo_op_state};

use super::virtual_row::capture_virtual_uncommitted;
pub(super) use crate::workbench_app::emit::bottom::git_log::log_models::{
    CommitContextMenuState, CommitMenuAction, DestructiveResetGuard, RepoOpBannerModel,
};

/// Non-blocking Git subprocess plan executed on the async worker pool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedGitOp {
    pub(crate) args: Vec<String>,
    pub(crate) label: &'static str,
    pub(crate) success_notice: String,
    pub(crate) pending_notice: String,
    pub(crate) can_enter_conflict: bool,
}

/// Captures exact dirty/untracked path lists and recoverable backup instructions.
pub(crate) fn capture_destructive_reset_guard(
    repo: &GitCliRepo,
    target_oid: &str,
    short_oid: &str,
    repo_gen: u64,
) -> DestructiveResetGuard {
    let mut affected_paths = Vec::new();
    let mut untracked_paths = Vec::new();
    if let Some(uncommitted) = capture_virtual_uncommitted(repo, repo_gen) {
        for file in uncommitted.files {
            if file.is_untracked {
                untracked_paths.push(file.path);
            } else {
                affected_paths.push(file.path);
            }
        }
    }
    let backup_note = format!(
        "执行前将创建可恢复备份引用 refs/kode-backup/reset-<时间戳>（共 {} 个跟踪改动、{} 个未跟踪文件，未跟踪文件不会被 reset --hard 删除）。",
        affected_paths.len(),
        untracked_paths.len()
    );
    DestructiveResetGuard {
        target_oid: target_oid.to_owned(),
        short_oid: short_oid.to_owned(),
        repo_gen,
        affected_paths,
        untracked_paths,
        backup_note,
        confirmed: false,
    }
}

/// Rejects stale or unconfirmed destructive resets before touching the working tree.
pub(crate) fn validate_reset_guard(
    guard: &DestructiveResetGuard,
    current_repo_gen: u64,
) -> Result<(), String> {
    if !guard.confirmed {
        return Err("硬重置尚未确认，已取消执行".to_owned());
    }
    if guard.repo_gen != current_repo_gen {
        return Err(format!(
            "仓库状态已变化（期望 gen={}，当前 gen={current_repo_gen}），请重新检查受影响路径后再执行",
            guard.repo_gen
        ));
    }
    Ok(())
}

/// Structured outcome produced after evaluating one `CommitMenuAction`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommitMenuExecution {
    CopiedToClipboard {
        label: &'static str,
        text: String,
    },
    RequestCreateBranch {
        target_oid: String,
        short_oid: String,
    },
    NeedsDestructiveConfirm(DestructiveResetGuard),
    Completed {
        notice: String,
    },
    #[allow(dead_code, reason = "Conflict entry reported via async wake banner and retained for API stability")]
    EnteredConflict {
        banner: RepoOpBannerModel,
    },
    Rejected {
        reason: String,
    },
}

/// Result of planning a commit context menu action prior to async worker dispatch.
pub(crate) enum MenuActionPlan {
    Immediate(CommitMenuExecution),
    AsyncOp(PlannedGitOp),
}

/// Creates a recoverable backup ref at `refs/kode-backup/reset-<epoch_ms>` prior to hard reset.
pub(crate) fn create_pre_reset_backup_ref(repo: &GitCliRepo) -> Result<String, String> {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seq = NEXT_RESET_REF_SEQ.fetch_add(1, Ordering::Relaxed);
    let stamp = (dur.as_millis() as u64).saturating_add(seq);
    kode_git::create_reset_backup_ref(repo, stamp)
        .map_err(|err| format!("无法创建硬重置备份引用: {err}"))
}

/// Plans one commit context menu action with live `repo_gen` validation without blocking.
pub(crate) fn plan_menu_action(
    repo: &GitCliRepo,
    menu: &CommitContextMenuState,
    action: CommitMenuAction,
    current_repo_gen: u64,
) -> MenuActionPlan {
    if menu.repo_gen != current_repo_gen {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: format!(
                "提交菜单已过期（期望 gen={}，当前 gen={current_repo_gen}），请重新右键选择",
                menu.repo_gen
            ),
        });
    }
    match action {
        CommitMenuAction::CopyHash => {
            MenuActionPlan::Immediate(CommitMenuExecution::CopiedToClipboard {
                label: "哈希",
                text: menu.oid.clone(),
            })
        }
        CommitMenuAction::CopyMessage => {
            MenuActionPlan::Immediate(CommitMenuExecution::CopiedToClipboard {
                label: "提交信息",
                text: menu.subject.clone(),
            })
        }
        CommitMenuAction::CreateBranchHere => {
            MenuActionPlan::Immediate(CommitMenuExecution::RequestCreateBranch {
                target_oid: menu.oid.clone(),
                short_oid: menu.short_oid.clone(),
            })
        }
        CommitMenuAction::ResetHard => {
            MenuActionPlan::Immediate(CommitMenuExecution::NeedsDestructiveConfirm(
                capture_destructive_reset_guard(repo, &menu.oid, &menu.short_oid, current_repo_gen),
            ))
        }
        CommitMenuAction::Checkout => plan_checkout_detached(repo, menu, current_repo_gen),
        CommitMenuAction::CherryPick => plan_conflict_capable_op(
            repo,
            vec!["cherry-pick".to_owned(), menu.oid.clone()],
            "遴选提交",
            format!("正在遴选提交 {}…", menu.short_oid),
            format!("已遴选提交 {}", menu.short_oid),
        ),
        CommitMenuAction::Revert => plan_conflict_capable_op(
            repo,
            vec!["revert".to_owned(), "--no-edit".to_owned(), menu.oid.clone()],
            "回退提交",
            format!("正在回退提交 {}…", menu.short_oid),
            format!("已回退提交 {}", menu.short_oid),
        ),
        CommitMenuAction::ResetMixed => plan_reset_mixed(repo, menu),
    }
}

fn plan_checkout_detached(
    repo: &GitCliRepo,
    menu: &CommitContextMenuState,
    repo_gen: u64,
) -> MenuActionPlan {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: format!("当前正在进行 {}，不能检出提交", op.label()),
        });
    }
    if capture_virtual_uncommitted(repo, repo_gen).is_some() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: "工作区有未提交更改，请先提交或暂存后再检出提交".to_owned(),
        });
    }
    MenuActionPlan::AsyncOp(PlannedGitOp {
        args: vec!["switch".to_owned(), "--detach".to_owned(), menu.oid.clone()],
        label: "检出提交",
        pending_notice: format!("正在检出游离提交 {}…", menu.short_oid),
        success_notice: format!("已检出游离提交 {}", menu.short_oid),
        can_enter_conflict: false,
    })
}

fn plan_reset_mixed(repo: &GitCliRepo, menu: &CommitContextMenuState) -> MenuActionPlan {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: format!("当前正在进行 {}，不能执行 Mixed 重置", op.label()),
        });
    }
    MenuActionPlan::AsyncOp(PlannedGitOp {
        args: vec!["reset".to_owned(), "--mixed".to_owned(), menu.oid.clone()],
        label: "Mixed 重置",
        pending_notice: format!("正在 Mixed 重置到 {}…", menu.short_oid),
        success_notice: format!("已 Mixed 重置到 {}（工作区更改已保留）", menu.short_oid),
        can_enter_conflict: false,
    })
}

fn plan_conflict_capable_op(
    repo: &GitCliRepo,
    args: Vec<String>,
    label: &'static str,
    pending_notice: String,
    success_notice: String,
) -> MenuActionPlan {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: format!("已有进行中的 {} 操作，请先继续或中止", op.label()),
        });
    }
    MenuActionPlan::AsyncOp(PlannedGitOp {
        args,
        label,
        pending_notice,
        success_notice,
        can_enter_conflict: true,
    })
}

/// Plans continuing the active multi-step Git operation after conflicts are resolved.
pub(crate) fn plan_continue_repo_op(
    repo: &GitCliRepo,
    repo_gen: u64,
) -> Result<Option<PlannedGitOp>, String> {
    let op = detect_repo_op_state(repo);
    let conflicts = capture_virtual_uncommitted(repo, repo_gen)
        .map(|row| row.conflict_paths())
        .unwrap_or_default();
    if !conflicts.is_empty() {
        return Err(format!(
            "仍有 {} 个冲突文件未解决，无法继续",
            conflicts.len()
        ));
    }
    let args: Vec<String> = match op {
        RepoOpState::Merge => vec!["commit".to_owned(), "--no-edit".to_owned()],
        RepoOpState::Rebase => vec!["rebase".to_owned(), "--continue".to_owned()],
        RepoOpState::CherryPick => vec!["cherry-pick".to_owned(), "--continue".to_owned()],
        RepoOpState::Revert => vec!["revert".to_owned(), "--continue".to_owned()],
        RepoOpState::ApplyMailbox => vec!["am".to_owned(), "--continue".to_owned()],
        RepoOpState::Normal => return Ok(None),
        _ => return Err(format!("暂不支持继续 {} 操作", op.label())),
    };
    Ok(Some(PlannedGitOp {
        args,
        label: "继续操作",
        pending_notice: format!("正在继续 {}…", op.label()),
        success_notice: format!("已完成 {}", op.label()),
        can_enter_conflict: true,
    }))
}

/// Plans aborting the active multi-step Git operation and restoring pre-operation state.
pub(crate) fn plan_abort_repo_op(repo: &GitCliRepo) -> Result<Option<PlannedGitOp>, String> {
    let op = detect_repo_op_state(repo);
    let args: Vec<String> = match op {
        RepoOpState::Merge => vec!["merge".to_owned(), "--abort".to_owned()],
        RepoOpState::Rebase => vec!["rebase".to_owned(), "--abort".to_owned()],
        RepoOpState::CherryPick => vec!["cherry-pick".to_owned(), "--abort".to_owned()],
        RepoOpState::Revert => vec!["revert".to_owned(), "--abort".to_owned()],
        RepoOpState::ApplyMailbox => vec!["am".to_owned(), "--abort".to_owned()],
        RepoOpState::Normal => return Ok(None),
        _ => return Err(format!("暂不支持中止 {} 操作", op.label())),
    };
    Ok(Some(PlannedGitOp {
        args,
        label: "中止操作",
        pending_notice: format!("正在中止 {}…", op.label()),
        success_notice: format!("已中止 {}", op.label()),
        can_enter_conflict: false,
    }))
}
