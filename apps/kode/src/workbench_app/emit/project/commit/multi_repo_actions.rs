// @author kongweiguang
#![deny(unsafe_code)]

//! One-click multi-repository Commit tree actions (switch active repo AND stage/open diff).

use std::time::Instant;

use kode_core::i18n::ArgValue;
use kode_git::{
    ChangeTreeEntry, GitCliRepo, StageCheckState, build_change_entries, stage_whole_files,
    unstage_whole_files,
};

use super::actions_ops::{
    format_stage_batch_command, preferred_diff_mode_for_entry, record_stage_console,
};
use super::menus::CommitMenuKind;
use crate::workbench_app::controller::git_multi_repo::force_sync_git_multi_ui;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::CommitActionPrompt;

/// Returns the active sub-repository worktree root, falling back to the workspace root.
pub(crate) fn active_repo_root(state: &WorkbenchState) -> Result<std::path::PathBuf, String> {
    let controller = state
        .controller
        .try_borrow()
        .map_err(|_| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
    Ok(controller.active_git_repo_root())
}

/// Converts a repository-relative path into a workspace-relative path for `open_file`.
pub(crate) fn repo_rel_to_workspace_rel(
    controller: &crate::workbench_app::controller::KodeWorkbench,
    rel_path: &str,
) -> String {
    let repo_root = controller.active_git_repo_root();
    let ws_root = std::path::PathBuf::from(controller.workspace_root_str());
    kode_core::format_relative_display_path(&ws_root, &repo_root.join(rel_path))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| rel_path.to_owned())
}

/// Packs `(repo_index, path_id)` into the 56-bit `CommitE2Msg` payload (16-bit repo + 40-bit path).
#[must_use]
pub(super) const fn pack_repo_path(repo_index: usize, path_id: u64) -> u64 {
    ((repo_index as u64) & 0xffff) | (path_id << 16)
}

/// Unpacks a payload produced by [`pack_repo_path`] back into `(repo_index, path_id)`.
#[must_use]
pub(super) const fn unpack_repo_path(raw: u64) -> (usize, u64) {
    ((raw & 0xffff) as usize, raw >> 16)
}

/// Switches the active repository to `repo_index` and opens Diff for `path_id` asynchronously.
///
/// Uses cached multi-repo stage state and spawns the diff computation on a background Git worker
/// so clicking a secondary sub-repo row never blocks the UI thread on synchronous `git` processes.
pub(super) fn switch_and_open_diff(
    state: &mut WorkbenchState,
    raw: u64,
) -> Result<(), String> {
    let (repo_index, path_id) = unpack_repo_path(raw);
    let Some(rel_path) = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
    else {
        return Ok(());
    };
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let Some(target_root) = controller.multi_repo_root_at(repo_index) else {
            return Ok(());
        };
        let stage_state = controller.cached_stage_state_in_repo(&target_root, &rel_path);
        let _ = controller.switch_active_git_repo(repo_index);
        let mode = preferred_diff_mode_for_entry(stage_state);
        controller.git_log_mut().open_diff_path_async(
            target_root,
            rel_path.clone(),
            None,
            mode,
            stage_state.is_none(),
        );
        controller.sync_diff_active();
    }
    state.shell.commit_drawers.tree_nav.select_path(&rel_path);
    force_sync_git_multi_ui(state);
    Ok(())
}

/// Switches to `repo_index` and toggles staging for one file synchronously in one click.
pub(super) fn switch_and_toggle_stage_file(
    state: &mut WorkbenchState,
    raw: u64,
) -> Result<(), String> {
    let (repo_index, path_id) = unpack_repo_path(raw);
    let Some(rel_path) = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
    else {
        return Ok(());
    };
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    let prompt = {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let Some(target_root) = controller.multi_repo_root_at(repo_index) else {
            return Ok(());
        };
        let _ = controller.switch_active_git_repo(repo_index);
        let repo = GitCliRepo::open(&target_root).map_err(|e| e.to_string())?;
        let entries = build_change_entries(
            repo.status().map_err(|e| e.to_string())?.entries(),
        );
        let stage_state = entries
            .iter()
            .find(|e| e.path() == rel_path)
            .map(ChangeTreeEntry::stage_state);
        let ws_rel = repo_rel_to_workspace_rel(&controller, &rel_path);
        match stage_state {
            Some(StageCheckState::Conflict) => {
                state.shell.notice = Some(tr_args(
                    "git-stage-conflict",
                    &[("path", ArgValue::Str(&rel_path))],
                ));
                None
            }
            Some(StageCheckState::PartiallyStaged) => {
                Some(CommitActionPrompt::PartiallyStaged { path: rel_path })
            }
            Some(StageCheckState::FullyStaged) => {
                let started = Instant::now();
                let res = unstage_whole_files(&repo, &[rel_path.as_str()])
                    .map_err(|e| format!("unstage failed: {e}"));
                let label = format!("git reset HEAD -- {rel_path}");
                record_stage_console(&mut controller, Some(&target_root), &label, started, &res);
                res?;
                refresh_active_multi_cache(&mut controller, &repo);
                None
            }
            Some(StageCheckState::Unstaged) | None => {
                if controller.is_open_file_dirty(&ws_rel) {
                    Some(CommitActionPrompt::DirtyOpenFile { path: rel_path })
                } else {
                    let started = Instant::now();
                    let res = stage_whole_files(&repo, &[rel_path.as_str()])
                        .map_err(|e| format!("stage failed: {e}"));
                    let label = format!("git add -- {rel_path}");
                    record_stage_console(&mut controller, Some(&target_root), &label, started, &res);
                    res?;
                    refresh_active_multi_cache(&mut controller, &repo);
                    None
                }
            }
            _ => None,
        }
    };
    state.shell.commit_prompt = prompt;
    force_sync_git_multi_ui(state);
    Ok(())
}

/// Switches to `repo_index` and toggles staging for all non-conflict, non-partial files in that repo.
pub(super) fn switch_and_toggle_stage_repo(
    state: &mut WorkbenchState,
    repo_index: usize,
) -> Result<(), String> {
    {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let Some(target_root) = controller.multi_repo_root_at(repo_index) else {
            return Ok(());
        };
        let _ = controller.switch_active_git_repo(repo_index);
        let repo = GitCliRepo::open(&target_root).map_err(|e| e.to_string())?;
        let entries = build_change_entries(
            repo.status().map_err(|e| e.to_string())?.entries(),
        );
        let to_stage: Vec<&str> = entries
            .iter()
            .filter(|e| {
                matches!(
                    e.stage_state(),
                    StageCheckState::Unstaged | StageCheckState::PartiallyStaged
                )
            })
            .map(ChangeTreeEntry::path)
            .collect();
        if !to_stage.is_empty() {
            let started = Instant::now();
            let res = stage_whole_files(&repo, &to_stage)
                .map_err(|e| format!("stage failed: {e}"));
            let label = format_stage_batch_command("git add --", &to_stage);
            record_stage_console(&mut controller, Some(&target_root), &label, started, &res);
            res?;
        } else {
            let staged: Vec<&str> = entries
                .iter()
                .filter(|e| e.stage_state() == StageCheckState::FullyStaged)
                .map(ChangeTreeEntry::path)
                .collect();
            if !staged.is_empty() {
                let started = Instant::now();
                let res = unstage_whole_files(&repo, &staged)
                    .map_err(|e| format!("unstage failed: {e}"));
                let label = format_stage_batch_command("git reset HEAD --", &staged);
                record_stage_console(&mut controller, Some(&target_root), &label, started, &res);
                res?;
            }
        }
        refresh_active_multi_cache(&mut controller, &repo);
    }
    force_sync_git_multi_ui(state);
    Ok(())
}

/// Switches to `repo_index` and opens the right-click context menu for one secondary repo file.
pub(super) fn switch_and_open_row_context_menu(
    state: &mut WorkbenchState,
    raw: u64,
) -> Result<(), String> {
    let (repo_index, path_id) = unpack_repo_path(raw);
    let Some(rel_path) = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
    else {
        return Ok(());
    };
    let target = CommitMenuKind::Row {
        path: rel_path.clone(),
    };
    if state.shell.commit_drawers.active_menu == target {
        state.shell.commit_drawers.active_menu = CommitMenuKind::None;
        return Ok(());
    }
    crate::workbench_app::messages::menu_bar::dismiss_competing_popups(state);
    {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        if controller.multi_repo_root_at(repo_index).is_none() {
            return Ok(());
        }
        let _ = controller.switch_active_git_repo(repo_index);
    }
    state.shell.commit_drawers.tree_nav.select_path(&rel_path);
    state.shell.commit_drawers.active_menu = target;
    force_sync_git_multi_ui(state);
    Ok(())
}

/// Synchronously mirrors freshly mutated repo entries into `git_multi` before the async open lands.
fn refresh_active_multi_cache(
    controller: &mut crate::workbench_app::controller::KodeWorkbench,
    repo: &GitCliRepo,
) {
    controller.sync_multi_cache_from_repo(repo);
}
