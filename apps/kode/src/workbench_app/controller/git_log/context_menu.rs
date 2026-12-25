// @author kongweiguang

//! Race-safe Commit right-click context menu execution, reset guard, and Continue/Abort ops.

use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_RESET_REF_SEQ: AtomicU64 = AtomicU64::new(1);

use kode_git::{GitCliRepo, RepoOpState, detect_repo_op_state};

use super::virtual_row::capture_virtual_uncommitted;
pub(super) use crate::workbench_app::emit::bottom::git_log::w9_types::{
    CommitContextMenuState, CommitMenuAction, DestructiveResetGuard, RepoOpBannerModel,
};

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
        "执行前将创建可恢复备份引用 refs/kode-backups/pre-reset-<时间戳>（共 {} 个跟踪改动、{} 个未跟踪文件，未跟踪文件不会被 reset --hard 删除）。",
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
    EnteredConflict {
        banner: RepoOpBannerModel,
    },
    Rejected {
        reason: String,
    },
}

/// Runs a `git` subcommand bound to `repo.worktree_dir()`, returning `(success, stderr)`.
pub(crate) fn run_git_op(repo: &GitCliRepo, args: &[&str]) -> Result<(bool, String), String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo.worktree_dir())
        .args(args)
        .output()
        .map_err(|error| format!("git {:?} failed to start: {error}", args))?;
    let stderr = kode_git::redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
    Ok((output.status.success(), stderr))
}

/// Creates a recoverable backup ref pointing at current `HEAD` prior to destructive reset.
pub(crate) fn create_pre_reset_backup_ref(repo: &GitCliRepo) -> Result<String, String> {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let ts = dur.as_secs();
    let nanos = dur.subsec_nanos();
    let seq = NEXT_RESET_REF_SEQ.fetch_add(1, Ordering::Relaxed);
    let ref_name = format!("refs/kode-backups/pre-reset-{ts}-{nanos:09}-{seq}");
    let (ok, stderr) = run_git_op(repo, &["update-ref", &ref_name, "HEAD"])?;
    if !ok {
        return Err(if stderr.is_empty() {
            "无法创建硬重置备份引用".to_owned()
        } else {
            format!("无法创建硬重置备份引用: {stderr}")
        });
    }
    Ok(ref_name)
}

/// Executes one non-destructive commit context menu action with live `repo_gen` validation.
pub(crate) fn execute_menu_action(
    repo: &GitCliRepo,
    menu: &CommitContextMenuState,
    action: CommitMenuAction,
    current_repo_gen: u64,
) -> Result<CommitMenuExecution, String> {
    if menu.repo_gen != current_repo_gen {
        return Ok(CommitMenuExecution::Rejected {
            reason: format!(
                "提交菜单已过期（期望 gen={}，当前 gen={current_repo_gen}），请重新右键选择",
                menu.repo_gen
            ),
        });
    }
    match action {
        CommitMenuAction::CopyHash => Ok(CommitMenuExecution::CopiedToClipboard {
            label: "哈希",
            text: menu.oid.clone(),
        }),
        CommitMenuAction::CopyMessage => Ok(CommitMenuExecution::CopiedToClipboard {
            label: "提交信息",
            text: menu.subject.clone(),
        }),
        CommitMenuAction::CreateBranchHere => Ok(CommitMenuExecution::RequestCreateBranch {
            target_oid: menu.oid.clone(),
            short_oid: menu.short_oid.clone(),
        }),
        CommitMenuAction::ResetHard => Ok(CommitMenuExecution::NeedsDestructiveConfirm(
            capture_destructive_reset_guard(repo, &menu.oid, &menu.short_oid, current_repo_gen),
        )),
        CommitMenuAction::Checkout => run_checkout_detached(repo, menu, current_repo_gen),
        CommitMenuAction::CherryPick => run_conflict_capable_op(
            repo,
            &["cherry-pick", &menu.oid],
            &format!("已遴选提交 {}", menu.short_oid),
            current_repo_gen,
        ),
        CommitMenuAction::Revert => run_conflict_capable_op(
            repo,
            &["revert", "--no-edit", &menu.oid],
            &format!("已回退提交 {}", menu.short_oid),
            current_repo_gen,
        ),
        CommitMenuAction::ResetMixed => run_reset_mixed(repo, menu),
    }
}

fn run_checkout_detached(
    repo: &GitCliRepo,
    menu: &CommitContextMenuState,
    repo_gen: u64,
) -> Result<CommitMenuExecution, String> {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return Ok(CommitMenuExecution::Rejected {
            reason: format!("当前正在进行 {}，不能检出提交", op.label()),
        });
    }
    if capture_virtual_uncommitted(repo, repo_gen).is_some() {
        return Ok(CommitMenuExecution::Rejected {
            reason: "工作区有未提交更改，请先提交或暂存后再检出提交".to_owned(),
        });
    }
    let (ok, stderr) = run_git_op(repo, &["switch", "--detach", &menu.oid])?;
    if !ok {
        return Ok(CommitMenuExecution::Rejected {
            reason: if stderr.is_empty() {
                "检出提交失败".to_owned()
            } else {
                format!("检出提交失败: {stderr}")
            },
        });
    }
    Ok(CommitMenuExecution::Completed {
        notice: format!("已检出游离提交 {}", menu.short_oid),
    })
}

fn run_reset_mixed(
    repo: &GitCliRepo,
    menu: &CommitContextMenuState,
) -> Result<CommitMenuExecution, String> {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return Ok(CommitMenuExecution::Rejected {
            reason: format!("当前正在进行 {}，不能执行 Mixed 重置", op.label()),
        });
    }
    let (ok, stderr) = run_git_op(repo, &["reset", "--mixed", &menu.oid])?;
    if !ok {
        return Ok(CommitMenuExecution::Rejected {
            reason: if stderr.is_empty() {
                "Mixed 重置失败".to_owned()
            } else {
                format!("Mixed 重置失败: {stderr}")
            },
        });
    }
    Ok(CommitMenuExecution::Completed {
        notice: format!("已 Mixed 重置到 {}（工作区更改已保留）", menu.short_oid),
    })
}

fn run_conflict_capable_op(
    repo: &GitCliRepo,
    args: &[&str],
    success_notice: &str,
    repo_gen: u64,
) -> Result<CommitMenuExecution, String> {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return Ok(CommitMenuExecution::Rejected {
            reason: format!("已有进行中的 {} 操作，请先继续或中止", op.label()),
        });
    }
    let (ok, stderr) = run_git_op(repo, args)?;
    if ok {
        return Ok(CommitMenuExecution::Completed {
            notice: success_notice.to_owned(),
        });
    }
    let next_op = detect_repo_op_state(repo);
    let conflicts = capture_virtual_uncommitted(repo, repo_gen)
        .map(|row| row.conflict_paths())
        .unwrap_or_default();
    if let Some(banner) = RepoOpBannerModel::from_repo_state(next_op, conflicts) {
        return Ok(CommitMenuExecution::EnteredConflict { banner });
    }
    Ok(CommitMenuExecution::Rejected {
        reason: if stderr.is_empty() {
            "Git 操作失败".to_owned()
        } else {
            stderr
        },
    })
}

/// Continues the currently active multi-step Git operation after conflicts are resolved.
pub(crate) fn continue_active_repo_op(repo: &GitCliRepo, repo_gen: u64) -> Result<String, String> {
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
    let args: &[&str] = match op {
        RepoOpState::Merge => &["commit", "--no-edit"],
        RepoOpState::Rebase => &["rebase", "--continue"],
        RepoOpState::CherryPick => &["cherry-pick", "--continue"],
        RepoOpState::Revert => &["revert", "--continue"],
        RepoOpState::ApplyMailbox => &["am", "--continue"],
        RepoOpState::Normal => return Ok("当前没有进行中的冲突操作".to_owned()),
        _ => return Err(format!("暂不支持继续 {} 操作", op.label())),
    };
    let (ok, stderr) = run_git_op(repo, args)?;
    if !ok {
        return Err(if stderr.is_empty() {
            format!("继续 {} 失败", op.label())
        } else {
            format!("继续 {} 失败: {stderr}", op.label())
        });
    }
    Ok(format!("已完成 {}", op.label()))
}

/// Aborts the currently active multi-step Git operation and restores pre-operation state.
pub(crate) fn abort_active_repo_op(repo: &GitCliRepo) -> Result<String, String> {
    let op = detect_repo_op_state(repo);
    let args: &[&str] = match op {
        RepoOpState::Merge => &["merge", "--abort"],
        RepoOpState::Rebase => &["rebase", "--abort"],
        RepoOpState::CherryPick => &["cherry-pick", "--abort"],
        RepoOpState::Revert => &["revert", "--abort"],
        RepoOpState::ApplyMailbox => &["am", "--abort"],
        RepoOpState::Normal => return Ok("当前没有进行中的冲突操作".to_owned()),
        _ => return Err(format!("暂不支持中止 {} 操作", op.label())),
    };
    let (ok, stderr) = run_git_op(repo, args)?;
    if !ok {
        return Err(if stderr.is_empty() {
            format!("中止 {} 失败", op.label())
        } else {
            format!("中止 {} 失败: {stderr}", op.label())
        });
    }
    Ok(format!("已中止 {}", op.label()))
}
