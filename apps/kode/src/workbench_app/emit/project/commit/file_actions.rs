// @author kongweiguang
#![deny(unsafe_code)]

//! Right-click file row actions for Commit panel (`Copy Path`, `Show History`, and single-file `Stash`).

use std::ffi::OsString;

use kode_core::i18n::ArgValue;
use kode_git::{GitCliRepo, GitCommandIsolation, GitOpKind, file_history};
use kpui::platform::PlatformCommand;

use super::actions_ops::active_repo_root;
use super::menus::CommitMenuKind;
use super::stash_history::refresh_stash_entries;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;

fn resolve_interned_path(state: &WorkbenchState, path_id: u64) -> Option<String> {
    state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
}

/// Copies the sanitized absolute path of a Commit row onto the system clipboard.
pub(super) fn copy_commit_file_path(
    state: &mut WorkbenchState,
    path_id: u64,
) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    let Some(rel_path) = resolve_interned_path(state, path_id) else {
        return Ok(());
    };
    let root = active_repo_root(state)?;
    let display = kode_core::format_display_path(&root.join(&rel_path));
    state
        .pending_commands
        .push(PlatformCommand::SetClipboardText {
            text: display.clone(),
        });
    state.shell.notice = Some(tr_args(
        "git-commit-copied-path",
        &[("path", ArgValue::Str(&display))],
    ));
    Ok(())
}

/// Loads `git log --follow` commit history for the clicked Commit file row and opens its popover.
pub(super) fn show_file_history_for_path(
    state: &mut WorkbenchState,
    path_id: u64,
) -> Result<(), String> {
    let Some(rel_path) = resolve_interned_path(state, path_id) else {
        state.shell.commit_drawers.active_menu = CommitMenuKind::None;
        return Ok(());
    };
    let root = active_repo_root(state)?;
    let repo = GitCliRepo::open(&root).map_err(|err| err.to_string())?;
    let entries = file_history(&repo, &rel_path, 20).map_err(|err| err.to_string())?;
    let count = entries.len();
    state.shell.commit_drawers.file_history_oids =
        entries.iter().map(|entry| entry.oid.clone()).collect();
    state.shell.commit_drawers.file_history_entries = entries
        .into_iter()
        .map(|entry| format!("{} · {} · {}", entry.short_oid, entry.author, entry.subject))
        .collect();
    state.shell.commit_drawers.recent_open = true;
    state.shell.commit_drawers.active_menu = CommitMenuKind::FileHistory {
        path: rel_path,
    };
    state.shell.notice = if count == 0 {
        Some(tr("git-file-history-empty"))
    } else {
        Some(tr_args(
            "git-file-history-loaded",
            &[("count", ArgValue::Int(count as i64))],
        ))
    };
    Ok(())
}

/// Stashes changes for a single selected file path using isolated Git command execution.
///
/// Runs `git stash push -u -m <msg> -- <rel_path>` through `GitCommandIsolation` so repository
/// hooks and `fsmonitor` remain disabled and unrelated dirty files stay untouched.
pub(super) fn stash_single_file(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    let Some(rel_path) = resolve_interned_path(state, path_id) else {
        return Ok(());
    };
    let root = active_repo_root(state)?;
    let repo = GitCliRepo::open(&root).map_err(|err| err.to_string())?;
    let msg = format!("{}: {rel_path}", tr("git-stash-default-msg"));
    let args = vec![
        OsString::from("stash"),
        OsString::from("push"),
        OsString::from("-u"),
        OsString::from("-m"),
        OsString::from(msg),
        OsString::from("--"),
        OsString::from(&rel_path),
    ];
    let output =
        GitCommandIsolation::build_command(GitOpKind::WorktreeMutating, &repo, false, &args)
            .map_err(|err| err.to_string())?
            .output()
            .map_err(|err| err.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(tr_args(
            "git-stash-failed",
            &[("err", ArgValue::Str(&stderr))],
        ));
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.refresh_git_state();
    }
    refresh_stash_entries(state);
    state.shell.notice = Some(tr_args(
        "git-commit-stash-file-saved",
        &[("path", ArgValue::Str(&rel_path))],
    ));
    Ok(())
}
