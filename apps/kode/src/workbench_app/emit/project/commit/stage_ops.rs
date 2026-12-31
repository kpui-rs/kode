// @author kongweiguang
#![deny(unsafe_code)]

//! Batched group/bucket stage-all and unstage-all helpers with `Git -> Console` audit logging.

use std::path::Path;
use std::time::Instant;

use kode_git::{ChangeTreeEntry, GitCliRepo, StageCheckState, stage_whole_files, unstage_whole_files};

use super::super::multi_repo_actions::active_repo_root;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;

/// Records one stage or unstage command outcome in the `Git -> Console` audit log.
pub(crate) fn record_stage_console(
    controller: &mut KodeWorkbench,
    repo_root: Option<&Path>,
    command_label: &str,
    started: Instant,
    result: &Result<(), String>,
) {
    let (exit_code, output) = match result {
        Ok(()) => (Some(0), ""),
        Err(err) => (Some(1), err.as_str()),
    };
    controller
        .git_log_mut()
        .record_git_console_in_repo(repo_root, command_label, started, exit_code, output);
}

/// Formats a concise `git add -- ...` or `git reset HEAD -- ...` audit label for `Git -> Console`.
pub(crate) fn format_stage_batch_command(prefix: &str, paths: &[&str]) -> String {
    const MAX_SHOWN: usize = 4;
    if paths.len() <= MAX_SHOWN {
        format!("{prefix} {}", paths.join(" "))
    } else {
        let shown = paths[..MAX_SHOWN].join(" ");
        format!("{prefix} {shown} ... (+{} more)", paths.len() - MAX_SHOWN)
    }
}

/// Loads live Git status entries for the active sub-repository (fallback workspace root).
pub(super) fn load_live_commit_entries(state: &WorkbenchState) -> Vec<ChangeTreeEntry> {
    let Ok(root) = active_repo_root(state) else {
        return Vec::new();
    };
    GitCliRepo::open(&root)
        .ok()
        .and_then(|repo| repo.status().ok())
        .map(|snap| kode_git::build_change_entries(snap.entries()))
        .unwrap_or_default()
}

/// Independently toggles staging for `Changes` (`unversioned = false`) or `Unversioned Files`.
///
/// Matches the group checkbox tri-state: unchecked and indeterminate (`PartiallyStaged`) buckets
/// stage every actionable file in one batched `git add -- <paths>` call, while fully checked
/// buckets unstage every staged file in one batched `git reset -q -- <paths>` call. Conflicted
/// entries remain untouched. In multi-repo mode the `Changes` root displays untracked files too,
/// so both tracked and untracked entries are included when `unversioned` is `false`.
pub(crate) fn toggle_stage_bucket(
    state: &mut WorkbenchState,
    unversioned: bool,
) -> Result<(), String> {
    let include_all_in_changes = !unversioned && state.shell.w6.git_multi.is_multi_repo();
    let root = active_repo_root(state)?;
    let repo = GitCliRepo::open(&root).map_err(|err| err.to_string())?;
    let entries = repo
        .status()
        .map(|snap| kode_git::build_change_entries(snap.entries()))
        .map_err(|err| err.to_string())?;
    let actionables: Vec<(String, StageCheckState)> = entries
        .iter()
        .filter(|entry| entry.stage_state() != StageCheckState::Conflict)
        .filter(|entry| include_all_in_changes || entry.is_untracked() == unversioned)
        .map(|entry| (entry.path().to_owned(), entry.stage_state()))
        .collect();
    if actionables.is_empty() {
        return Ok(());
    }
    let needs_stage = actionables
        .iter()
        .any(|(_, s)| *s != StageCheckState::FullyStaged);
    let target_paths: Vec<&str> = actionables
        .iter()
        .filter(|(_, s)| {
            if needs_stage {
                *s != StageCheckState::FullyStaged
            } else {
                *s == StageCheckState::FullyStaged
            }
        })
        .map(|(path, _)| path.as_str())
        .collect();
    if target_paths.is_empty() {
        return Ok(());
    }
    let started = Instant::now();
    let (cmd_prefix, op_result) = if needs_stage {
        (
            "git add --",
            stage_whole_files(&repo, &target_paths).map_err(|e| format!("stage failed: {e}")),
        )
    } else {
        (
            "git reset HEAD --",
            unstage_whole_files(&repo, &target_paths).map_err(|e| format!("unstage failed: {e}")),
        )
    };
    let cmd_label = format_stage_batch_command(cmd_prefix, &target_paths);
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    record_stage_console(&mut controller, Some(&root), &cmd_label, started, &op_result);
    if op_result.is_ok() {
        controller.refresh_git_state();
    }
    op_result
}
