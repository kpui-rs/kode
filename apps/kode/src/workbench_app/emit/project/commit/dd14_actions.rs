// @author kongweiguang
#![deny(unsafe_code)]

//! DD-14 action executors for 3-way merge, line staging, discard confirmation, stash rows, and rebase.

use kode_core::i18n::ArgValue;
use kode_git::{
    GitCliRepo, MergeConflictAction, StageLine, StashPopOutcome, apply_stash, drop_stash,
    list_stashes, pop_stash, stash_diff,
};

use super::super::stash_history::refresh_stash_entries;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::WorkbenchState;

/// Encodes a selectable diff line into a compact `u64` payload (`bit 0 = is_new`, `bit 1 = shift`).
#[must_use]
pub(crate) const fn encode_stage_line(line: StageLine, shift: bool) -> u64 {
    let (is_new, idx) = match line {
        StageLine::Old(idx) => (0_u64, idx as u64),
        StageLine::New(idx) => (1_u64, idx as u64),
    };
    let shift_bit = if shift { 2_u64 } else { 0_u64 };
    is_new | shift_bit | (idx << 2)
}

/// Decodes a `u64` payload back into `(StageLine, shift)`.
#[must_use]
pub(crate) const fn decode_stage_line(raw: u64) -> (StageLine, bool) {
    let is_new = (raw & 1) != 0;
    let shift = (raw & 2) != 0;
    let idx = (raw >> 2) as usize;
    let line = if is_new {
        StageLine::New(idx)
    } else {
        StageLine::Old(idx)
    };
    (line, shift)
}

/// Opens a repository handle at the active sub-repository root (fallback workspace root).
fn open_repo(state: &WorkbenchState) -> Result<GitCliRepo, String> {
    let root = super::super::actions_ops::active_repo_root(state)?;
    GitCliRepo::open(&root).map_err(|err| err.to_string())
}

fn lookup_path(state: &WorkbenchState, path_id: u64) -> Option<String> {
    state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
}

/// Confirms discarding changes on the pending file path with backup-path recovery notice.
pub(super) fn confirm_discard_file(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    let path = lookup_path(state, path_id)
        .or_else(|| state.shell.commit_drawers.pending_discard_path.clone());
    let Some(path) = path else {
        state.shell.commit_drawers.pending_discard_path = None;
        return Ok(());
    };
    state.shell.commit_drawers.pending_discard_path = None;
    let record = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?
        .discard_file_with_backup(&path)?;
    let _ = crate::workbench_app::controller::git_multi_repo::sync_git_multi_ui(state);
    crate::workbench_app::controller::git_commit::apply::invalidate_and_refresh_editor_gutter(state);
    state.shell.notice = Some(if record.backup_path.is_dir() {
        tr_args(
            "git-discard-restored-deleted",
            &[("path", ArgValue::Str(&record.path))],
        )
    } else {
        let backup = kode_core::format_display_path(&record.backup_path);
        tr_args(
            "git-discard-restored-backup",
            &[
                ("path", ArgValue::Str(&record.path)),
                ("backup", ArgValue::Str(&backup)),
            ],
        )
    });
    Ok(())
}

/// Applies `stash@{idx}` without dropping it, reporting conflicts or overlapping edits clearly.
pub(super) fn apply_stash_at(state: &mut WorkbenchState, index: usize) -> Result<(), String> {
    let repo = open_repo(state)?;
    let stashes = list_stashes(&repo).map_err(|e| e.to_string())?;
    let Some(entry) = stashes.get(index) else {
        refresh_stash_entries(state);
        return Ok(());
    };
    let outcome = apply_stash(&repo, &entry.selector, true).map_err(|e| e.to_string())?;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        if matches!(
            outcome,
            StashPopOutcome::Applied | StashPopOutcome::ConflictPreservedStash { .. }
        ) {
            let _ = c.reload_open_buffers_after_checkout();
        }
        c.refresh_git_state();
    }
    refresh_stash_entries(state);
    set_stash_outcome_notice(state, &entry.selector, outcome, false);
    Ok(())
}

/// Pops `stash@{idx}` safely (never drops on conflict).
pub(super) fn pop_stash_at(state: &mut WorkbenchState, index: usize) -> Result<(), String> {
    let repo = open_repo(state)?;
    let stashes = list_stashes(&repo).map_err(|e| e.to_string())?;
    let Some(entry) = stashes.get(index) else {
        refresh_stash_entries(state);
        return Ok(());
    };
    let outcome = pop_stash(&repo, &entry.selector, true).map_err(|e| e.to_string())?;
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        if matches!(
            outcome,
            StashPopOutcome::Applied | StashPopOutcome::ConflictPreservedStash { .. }
        ) {
            let _ = c.reload_open_buffers_after_checkout();
        }
        c.refresh_git_state();
    }
    refresh_stash_entries(state);
    set_stash_outcome_notice(state, &entry.selector, outcome, true);
    Ok(())
}

fn set_stash_outcome_notice(
    state: &mut WorkbenchState,
    selector: &str,
    outcome: StashPopOutcome,
    popped: bool,
) {
    state.shell.notice = Some(match outcome {
        StashPopOutcome::Applied if popped => {
            format!("Applied and dropped {selector}") // I18N-ALLOW: pending Gate 4 shared FTL key
        }
        StashPopOutcome::Applied => {
            format!("Applied {selector} (kept in stash list)") // I18N-ALLOW: pending Gate 4 shared FTL key
        }
        StashPopOutcome::DirtyPreflightBlocked { overlapping_paths } => {
            let paths = overlapping_paths.join(", ");
            tr_args("git-stash-blocked", &[("paths", ArgValue::Str(&paths))])
        }
        StashPopOutcome::ConflictPreservedStash { conflict_paths, .. } => {
            let paths = conflict_paths.join(", ");
            tr_args("git-stash-conflict", &[("paths", ArgValue::Str(&paths))])
        }
    });
}

/// Drops `stash@{idx}` after explicit user confirmation.
pub(super) fn confirm_drop_stash_at(state: &mut WorkbenchState, index: usize) -> Result<(), String> {
    state.shell.commit_drawers.pending_drop_stash = None;
    let repo = open_repo(state)?;
    let stashes = list_stashes(&repo).map_err(|e| e.to_string())?;
    let Some(entry) = stashes.get(index) else {
        refresh_stash_entries(state);
        return Ok(());
    };
    drop_stash(&repo, &entry.selector).map_err(|e| e.to_string())?;
    refresh_stash_entries(state);
    state.shell.notice = Some(format!("Dropped {}", entry.selector)); // I18N-ALLOW: pending Gate 4 shared FTL key
    Ok(())
}

/// Opens a compact diff summary for `stash@{idx}` and shows its touched line stats.
pub(super) fn view_stash_diff_at(state: &mut WorkbenchState, index: usize) -> Result<(), String> {
    let repo = open_repo(state)?;
    let stashes = list_stashes(&repo).map_err(|e| e.to_string())?;
    let Some(entry) = stashes.get(index) else {
        refresh_stash_entries(state);
        return Ok(());
    };
    let diff = stash_diff(&repo, &entry.selector).map_err(|e| e.to_string())?;
    let added = diff
        .lines()
        .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
        .count();
    let removed = diff
        .lines()
        .filter(|l| l.starts_with('-') && !l.starts_with("---"))
        .count();
    state.shell.commit_drawers.stash_diff_preview = Some((entry.selector.clone(), diff));
    state.shell.notice = Some(format!(
        "{}: +{added} -{removed} ({} files)", // I18N-ALLOW: pending Gate 4 shared FTL key
        entry.selector, entry.file_count
    ));
    Ok(())
}

/// Resolves one conflict block by ID in the persistent 3-way merge controller state.
pub(super) fn merge_resolve_id(
    state: &mut WorkbenchState,
    conflict_id: usize,
    action: MergeConflictAction,
) -> Result<(), String> {
    let mut c = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let _ = c.git_log_mut().resolve_merge_conflict_by_id(conflict_id, action);
    c.sync_diff_active();
    Ok(())
}

/// Undoes one resolved conflict block back to unresolved.
pub(super) fn merge_undo_id(state: &mut WorkbenchState, conflict_id: usize) -> Result<(), String> {
    let mut c = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let _ = c.git_log_mut().undo_merge_conflict_by_id(conflict_id);
    c.sync_diff_active();
    Ok(())
}

/// Applies the assembled 3-way merge result and stages the file via `git add`.
pub(super) fn merge_apply_resolved(state: &mut WorkbenchState) -> Result<(), String> {
    let path = {
        let mut c = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let resolved_path = c.git_log_mut().apply_and_mark_merge_resolved()?;
        c.refresh_git_state();
        c.sync_diff_active();
        resolved_path
    };
    state.shell.notice = Some(format!("Resolved and staged {path}")); // I18N-ALLOW: pending Gate 4 shared FTL key
    Ok(())
}

/// Stages, unstages, or reverts currently selected diff lines using 3-text synthesis.
pub(super) fn apply_diff_selected_lines(
    state: &mut WorkbenchState,
    op: DiffLineOp,
) -> Result<(), String> {
    let count = {
        let mut c = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let count = match op {
            DiffLineOp::Stage => c.git_log_mut().stage_selected_diff_lines()?,
            DiffLineOp::Unstage => c.git_log_mut().unstage_selected_diff_lines()?,
            DiffLineOp::Revert => c.git_log_mut().revert_selected_diff_lines()?,
        };
        c.refresh_git_state();
        c.sync_diff_active();
        count
    };
    state.shell.notice = Some(match op {
        DiffLineOp::Stage => format!("Staged {count} line(s)"), // I18N-ALLOW: pending Gate 4 shared FTL key
        DiffLineOp::Unstage => format!("Unstaged {count} line(s)"), // I18N-ALLOW: pending Gate 4 shared FTL key
        DiffLineOp::Revert => format!("Reverted {count} line(s)"), // I18N-ALLOW: pending Gate 4 shared FTL key
    });
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DiffLineOp {
    Stage,
    Unstage,
    Revert,
}
