// @author kongweiguang
#![deny(unsafe_code)]

//! Branch merge and preflight-checked delete / force-delete (`-D`) reducer helpers for Wave 9 / Wave E.

use super::{WorkbenchState, lookup_interned};
use crate::workbench_app::messages::reduce;

/// Executes a preflight-validated branch merge into `HEAD`.
pub(super) fn reduce_branch_merge(state: &mut WorkbenchState, ref_id: u64) -> Result<(), String> {
    let Some(full_ref) = lookup_interned(state, ref_id) else {
        return Ok(());
    };
    let outcome = reduce::controller_mut(state)?.merge_branch_checked(&full_ref)?;
    let notice = match outcome {
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::AlreadyUpToDate => {
            "当前分支已是最新，无需合并".to_owned()
        }
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::Merged {
            summary,
        } => {
            if summary.is_empty() {
                "合并完成".to_owned()
            } else {
                format!("合并完成：{summary}")
            }
        }
        crate::workbench_app::controller::git_commit::branch_ops::MergeOutcome::Conflict {
            paths,
        } => format!(
            "合并存在 {} 个冲突文件，请在 Git 日志中继续或中止",
            paths.len()
        ),
    };
    let _ = reduce::with_controller(state, |c| c.git_log_mut().refresh());
    state.shell.notice = Some(notice);
    Ok(())
}

/// Runs preflight validation before deleting a local branch, honoring explicit `force` (`-D`).
pub(super) fn reduce_branch_delete(
    state: &mut WorkbenchState,
    ref_id: u64,
    force: bool,
) -> Result<(), String> {
    let Some(full_ref) = lookup_interned(state, ref_id) else {
        return Ok(());
    };
    let preflight = reduce::controller_mut(state)?.preflight_delete_branch(&full_ref);
    if !preflight.allowed {
        return Err(preflight
            .reject_reason
            .unwrap_or_else(|| "branch deletion rejected".to_owned()));
    }
    if !preflight.is_merged && !force {
        let warning = preflight.warning.unwrap_or_else(|| {
            format!(
                "Branch '{}' is not fully merged; confirm Force Delete (-D)",
                preflight.branch
            )
        });
        state.shell.notice = Some(warning);
        return Ok(());
    }
    let name = reduce::controller_mut(state)?.delete_branch_checked(&full_ref, force)?;
    let _ = reduce::with_controller(state, |c| c.git_log_mut().refresh());
    state.shell.notice = Some(if force {
        format!("已强制删除分支 (-D)：{name}")
    } else {
        format!("已删除分支：{name}")
    });
    Ok(())
}
