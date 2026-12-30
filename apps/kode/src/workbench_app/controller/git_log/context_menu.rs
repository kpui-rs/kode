// @author kongweiguang

//! Race-safe Commit right-click context menu planners, reset guard, and Continue/Abort ops.
//!
//! All subprocess execution is decoupled into `PlannedGitOp` descriptions dispatched
//! non-blockingly by `GitLogController::spawn_menu_op`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_RESET_REF_SEQ: AtomicU64 = AtomicU64::new(1);

use kode_core::i18n::ArgValue;
use kode_git::{GitCliRepo, RepoOpState, detect_repo_op_state};

use super::virtual_row::capture_virtual_uncommitted;
pub(super) use crate::workbench_app::emit::bottom::git_log::log_models::{
    CommitContextMenuState, CommitMenuAction, DestructiveResetGuard, RepoOpBannerModel,
};
use crate::workbench_app::i18n::{tr, tr_args};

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
    let backup_note = tr_args(
        "git-reset-backup-note",
        &[
            ("tracked", ArgValue::Int(affected_paths.len() as i64)),
            ("untracked", ArgValue::Int(untracked_paths.len() as i64)),
        ],
    );
    DestructiveResetGuard {
        target_oid: target_oid.to_owned(),
        short_oid: short_oid.to_owned(),
        repo_gen,
        repo_root: repo.worktree_dir().to_path_buf(),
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
        return Err(tr("git-reset-unconfirmed"));
    }
    if guard.repo_gen != current_repo_gen {
        return Err(tr_args(
            "git-reset-stale-repo",
            &[
                ("expected", ArgValue::Int(guard.repo_gen as i64)),
                ("current", ArgValue::Int(current_repo_gen as i64)),
            ],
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
    kode_git::create_reset_backup_ref(repo, stamp).map_err(|err| {
        tr_args(
            "git-reset-backup-failed",
            &[("err", ArgValue::Str(&err.to_string()))],
        )
    })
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
            reason: tr_args(
                "git-menu-stale",
                &[
                    ("expected", ArgValue::Int(menu.repo_gen as i64)),
                    ("current", ArgValue::Int(current_repo_gen as i64)),
                ],
            ),
        });
    }
    match action {
        CommitMenuAction::CopyHash => {
            MenuActionPlan::Immediate(CommitMenuExecution::CopiedToClipboard {
                label: "git-copy-hash-label",
                text: menu.oid.clone(),
            })
        }
        CommitMenuAction::CopyMessage => {
            MenuActionPlan::Immediate(CommitMenuExecution::CopiedToClipboard {
                label: "git-copy-msg-label",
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
            "git-cherry-pick-label",
            tr_args("git-cherry-pick-bg", &[("short", ArgValue::Str(&menu.short_oid))]),
            tr_args("git-cherry-pick-done", &[("short", ArgValue::Str(&menu.short_oid))]),
        ),
        CommitMenuAction::Revert => plan_conflict_capable_op(
            repo,
            vec!["revert".to_owned(), "--no-edit".to_owned(), menu.oid.clone()],
            "git-revert-label",
            tr_args("git-revert-bg", &[("short", ArgValue::Str(&menu.short_oid))]),
            tr_args("git-revert-done", &[("short", ArgValue::Str(&menu.short_oid))]),
        ),
        CommitMenuAction::ResetMixed => plan_reset_mixed(repo, menu),
        CommitMenuAction::ResetSoft => plan_reset_soft(repo, menu),
        CommitMenuAction::CreateTag => MenuActionPlan::Immediate(CommitMenuExecution::Completed {
            notice: tr_args(
                "git-w22-tag-prompt-title",
                &[("short", ArgValue::Str(&menu.short_oid))],
            ),
        }),
        CommitMenuAction::ShowDiffWithLocal => {
            MenuActionPlan::Immediate(CommitMenuExecution::Completed {
                notice: tr("git-w22-menu-diff-local"),
            })
        }
    }
}

fn plan_reset_soft(repo: &GitCliRepo, menu: &CommitContextMenuState) -> MenuActionPlan {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: tr_args(
                "git-w22-reset-soft-busy",
                &[("op", ArgValue::Str(op.label()))],
            ),
        });
    }
    MenuActionPlan::AsyncOp(PlannedGitOp {
        args: vec!["reset".to_owned(), "--soft".to_owned(), menu.oid.clone()],
        label: "git-w22-reset-soft-label",
        pending_notice: tr_args(
            "git-w22-reset-soft-bg",
            &[("short", ArgValue::Str(&menu.short_oid))],
        ),
        success_notice: tr_args(
            "git-w22-reset-soft-done",
            &[("short", ArgValue::Str(&menu.short_oid))],
        ),
        can_enter_conflict: false,
    })
}

fn plan_checkout_detached(
    repo: &GitCliRepo,
    menu: &CommitContextMenuState,
    repo_gen: u64,
) -> MenuActionPlan {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: tr_args("git-checkout-busy", &[("op", ArgValue::Str(op.label()))]),
        });
    }
    if capture_virtual_uncommitted(repo, repo_gen).is_some() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: tr("git-checkout-dirty"),
        });
    }
    MenuActionPlan::AsyncOp(PlannedGitOp {
        args: vec!["switch".to_owned(), "--detach".to_owned(), menu.oid.clone()],
        label: "git-checkout-label",
        pending_notice: tr_args("git-checkout-bg", &[("short", ArgValue::Str(&menu.short_oid))]),
        success_notice: tr_args("git-checkout-done", &[("short", ArgValue::Str(&menu.short_oid))]),
        can_enter_conflict: false,
    })
}

fn plan_reset_mixed(repo: &GitCliRepo, menu: &CommitContextMenuState) -> MenuActionPlan {
    let op = detect_repo_op_state(repo);
    if !op.is_normal() {
        return MenuActionPlan::Immediate(CommitMenuExecution::Rejected {
            reason: tr_args("git-reset-mixed-busy", &[("op", ArgValue::Str(op.label()))]),
        });
    }
    MenuActionPlan::AsyncOp(PlannedGitOp {
        args: vec!["reset".to_owned(), "--mixed".to_owned(), menu.oid.clone()],
        label: "git-reset-mixed-label",
        pending_notice: tr_args("git-reset-mixed-bg", &[("short", ArgValue::Str(&menu.short_oid))]),
        success_notice: tr_args("git-reset-mixed-done", &[("short", ArgValue::Str(&menu.short_oid))]),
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
            reason: tr_args("git-op-already-running", &[("op", ArgValue::Str(op.label()))]),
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
        return Err(tr_args(
            "git-continue-conflicts",
            &[("count", ArgValue::Int(conflicts.len() as i64))],
        ));
    }
    let args: Vec<String> = match op {
        RepoOpState::Merge => vec!["commit".to_owned(), "--no-edit".to_owned()],
        RepoOpState::Rebase => vec!["rebase".to_owned(), "--continue".to_owned()],
        RepoOpState::CherryPick => vec!["cherry-pick".to_owned(), "--continue".to_owned()],
        RepoOpState::Revert => vec!["revert".to_owned(), "--continue".to_owned()],
        RepoOpState::ApplyMailbox => vec!["am".to_owned(), "--continue".to_owned()],
        RepoOpState::Normal => return Ok(None),
        _ => {
            return Err(tr_args(
                "git-continue-unsupported",
                &[("op", ArgValue::Str(op.label()))],
            ));
        }
    };
    Ok(Some(PlannedGitOp {
        args,
        label: "git-continue-label",
        pending_notice: tr_args("git-continue-bg", &[("op", ArgValue::Str(op.label()))]),
        success_notice: tr_args("git-continue-done", &[("op", ArgValue::Str(op.label()))]),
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
        _ => {
            return Err(tr_args(
                "git-abort-unsupported",
                &[("op", ArgValue::Str(op.label()))],
            ));
        }
    };
    Ok(Some(PlannedGitOp {
        args,
        label: "git-abort-label",
        pending_notice: tr_args("git-abort-bg", &[("op", ArgValue::Str(op.label()))]),
        success_notice: tr_args("git-abort-done", &[("op", ArgValue::Str(op.label()))]),
        can_enter_conflict: false,
    }))
}
