// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 21 Commit panel action executors (Jump to Source, Last Commit recall, history cycling,
//! pre-commit checks toggle, and Commit options menu).

use super::actions::CommitE2Msg;
use super::actions_ops::{active_repo_root, repo_rel_to_workspace_rel};
use super::drawers::RecentCommitMessage;
use super::menus::CommitMenuKind;
use crate::workbench_app::controller::git_commit::pre_commit::{
    PreCommitOptions, apply_pre_commit_checks, format_pre_commit_notice,
};
use crate::workbench_app::controller::git_commit::quick_ops::read_head_full_message;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// Maximum recent commit entries displayed inside the `Last commit` popover.
const MAX_LAST_COMMIT_PICKER_ITEMS: usize = 8;

/// Dispatches Wave 21/22 toolbar and composer actions; returns `None` for other variants.
pub(super) fn try_reduce_w21_msg(
    state: &mut WorkbenchState,
    msg: CommitE2Msg,
) -> Option<Result<(), String>> {
    match msg {
        CommitE2Msg::OpenSelectedSource => Some(open_selected_file_source(state)),
        CommitE2Msg::JumpToSourcePath(path_id) => Some(jump_to_source_path(state, path_id)),
        CommitE2Msg::RecallLastCommit => Some(recall_last_commit_message(state)),
        CommitE2Msg::ToggleLastCommitMenu => Some(toggle_last_commit_menu(state)),
        CommitE2Msg::PickLastCommit(idx) => Some(pick_last_commit(state, idx as usize)),
        CommitE2Msg::CycleMessageHistory => Some(cycle_message_history(state)),
        CommitE2Msg::ToggleReformatChecks => {
            state.shell.commit_composer.reformat_changed =
                !state.shell.commit_composer.reformat_changed;
            Some(Ok(()))
        }
        CommitE2Msg::ToggleEnsureFinalNewline => {
            state.shell.commit_composer.ensure_final_newline =
                !state.shell.commit_composer.ensure_final_newline;
            Some(Ok(()))
        }
        CommitE2Msg::ToggleChecksMenu => {
            if state.shell.commit_drawers.active_menu == CommitMenuKind::PreCommitChecks {
                state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            } else {
                crate::workbench_app::messages::menu_bar::dismiss_competing_popups(state);
                state.shell.commit_drawers.active_menu = CommitMenuKind::PreCommitChecks;
            }
            Some(Ok(()))
        }
        CommitE2Msg::RunPreCommitChecksNow => Some(run_pre_commit_checks_now(state)),
        CommitE2Msg::ToggleCommitOptions => {
            if state.shell.commit_drawers.active_menu == CommitMenuKind::More {
                state.shell.commit_drawers.active_menu = CommitMenuKind::None;
            } else {
                crate::workbench_app::messages::menu_bar::dismiss_competing_popups(state);
                super::stash_history::refresh_stash_entries(state);
                state.shell.commit_drawers.active_menu = CommitMenuKind::More;
            }
            Some(Ok(()))
        }
        _ => None,
    }
}

/// Executes pre-commit whitespace/newline checks on staged files immediately from the options menu.
fn run_pre_commit_checks_now(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    let opts = PreCommitOptions {
        trim_trailing_ws: state.shell.commit_composer.reformat_changed,
        ensure_final_newline: state.shell.commit_composer.ensure_final_newline,
    };
    let effective = if opts.any_enabled() {
        opts
    } else {
        PreCommitOptions {
            trim_trailing_ws: true,
            ensure_final_newline: true,
        }
    };
    let root = active_repo_root(state)?;
    let summary = apply_pre_commit_checks(&root, effective)?;
    if summary.modified_files > 0
        && let Ok(mut controller) = state.controller.try_borrow_mut()
    {
        controller.refresh_git_state();
    }
    state.shell.notice = Some(format_pre_commit_notice(&summary));
    Ok(())
}

/// Opens the editable source file for the currently selected (or first changed) Commit entry.
pub(super) fn open_selected_file_source(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    let selected = state
        .shell
        .commit_drawers
        .tree_nav
        .selected_path()
        .map(str::to_owned);
    let root = active_repo_root(state)?;
    let entries = kode_git::GitCliRepo::open(&root)
        .ok()
        .and_then(|repo| repo.status().ok())
        .map(|snap| kode_git::build_change_entries(snap.entries()))
        .unwrap_or_default();
    let target = selected
        .filter(|path| entries.iter().any(|e| e.path() == path))
        .or_else(|| entries.first().map(|e| e.path().to_owned()));
    if let Some(rel_path) = target {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let ws_rel = repo_rel_to_workspace_rel(&controller, &rel_path);
        controller.open_file(&ws_rel)?;
        drop(controller);
        state.shell.active_input = ActiveInput::Editor;
        state.shell.commit_drawers.tree_nav.select_path(&rel_path);
    }
    Ok(())
}

/// Opens a specific Commit tree row path in the editor, focuses it, and closes the row menu.
pub(super) fn jump_to_source_path(state: &mut WorkbenchState, path_id: u64) -> Result<(), String> {
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    let rel_path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned));
    let Some(rel_path) = rel_path else {
        return Ok(());
    };
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let ws_rel = repo_rel_to_workspace_rel(&controller, &rel_path);
    controller.open_file(&ws_rel)?;
    drop(controller);
    state.shell.active_input = ActiveInput::Editor;
    state.shell.commit_drawers.tree_nav.select_path(&rel_path);
    Ok(())
}

/// Reads the last `limit` commit messages from the active repository with multi-line fidelity.
pub(super) fn load_recent_commit_messages(
    state: &WorkbenchState,
    limit: usize,
) -> Vec<RecentCommitMessage> {
    let mut items = Vec::new();
    if let Ok(root) = active_repo_root(state)
        && let Ok(repo) = kode_git::GitCliRepo::open(&root)
    {
        let args = [
            std::ffi::OsString::from("log"),
            std::ffi::OsString::from(format!("-n{limit}")),
            std::ffi::OsString::from("--format=%h%x1f%s%x1f%B%x1e"),
        ];
        if let Ok(mut cmd) = kode_git::GitCommandIsolation::build_command(
            kode_git::GitOpKind::ReadOnly,
            &repo,
            false,
            &args,
        ) && let Ok(out) = cmd.output()
            && out.status.success()
        {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for rec in stdout.split('\x1e') {
                let mut fields = rec.trim_matches(['\r', '\n']).splitn(3, '\x1f');
                let (Some(short), Some(subj), Some(body)) =
                    (fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                let full_message = body.trim().to_owned();
                if full_message.is_empty() {
                    continue;
                }
                let subject = if subj.trim().is_empty() {
                    full_message.lines().next().unwrap_or("").trim().to_owned()
                } else {
                    subj.trim().to_owned()
                };
                items.push(RecentCommitMessage {
                    short_oid: short.trim().to_owned(),
                    subject,
                    full_message,
                });
            }
        }
    }
    if items.is_empty() {
        for msg in state.shell.commit_composer.message_history.iter().rev() {
            let trimmed = msg.trim();
            if trimmed.is_empty() {
                continue;
            }
            items.push(RecentCommitMessage {
                short_oid: String::new(),
                subject: trimmed.lines().next().unwrap_or("").trim().to_owned(),
                full_message: trimmed.to_owned(),
            });
            if items.len() >= limit {
                break;
            }
        }
    }
    items
}

/// Toggles the anchored `Last commit` popover listing the last ~8 commit messages.
pub(super) fn toggle_last_commit_menu(state: &mut WorkbenchState) -> Result<(), String> {
    if state.shell.commit_drawers.active_menu == CommitMenuKind::LastCommitHistory {
        state.shell.commit_drawers.active_menu = CommitMenuKind::None;
        return Ok(());
    }
    crate::workbench_app::messages::menu_bar::dismiss_competing_popups(state);
    state.shell.commit_drawers.recent_commits =
        load_recent_commit_messages(state, MAX_LAST_COMMIT_PICKER_ITEMS);
    state.shell.commit_drawers.active_menu = CommitMenuKind::LastCommitHistory;
    Ok(())
}

/// Populates the commit message composer from one selected entry in `Last commit` history.
pub(super) fn pick_last_commit(state: &mut WorkbenchState, index: usize) -> Result<(), String> {
    let selected = state
        .shell
        .commit_drawers
        .recent_commits
        .get(index)
        .map(|entry| entry.full_message.clone());
    state.shell.commit_drawers.active_menu = CommitMenuKind::None;
    if let Some(msg) = selected {
        let trimmed = msg.trim();
        if !trimmed.is_empty() {
            state.shell.commit_composer.replace_all(trimmed, 0);
            state.shell.commit_message = trimmed.to_owned();
            state.shell.active_input = ActiveInput::Commit;
        }
    }
    Ok(())
}

/// Loads the most recent commit message into the composer from `HEAD` or history.
pub(super) fn recall_last_commit_message(state: &mut WorkbenchState) -> Result<(), String> {
    let repo_root = active_repo_root(state).ok();
    let candidate = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.git_log().cached_head_meta().full_message.clone())
        .or_else(|| repo_root.as_deref().and_then(read_head_full_message))
        .or_else(|| state.controller.try_borrow().ok().and_then(|c| c.head_commit_message()))
        .or_else(|| state.shell.commit_composer.last_message().map(str::to_owned))
        .or_else(|| {
            state
                .shell
                .commit_composer
                .undo_snapshot
                .as_ref()
                .and_then(|snap| snap.head_subject.clone())
        });
    if let Some(msg) = candidate {
        let trimmed = msg.trim();
        if !trimmed.is_empty() {
            state.shell.commit_composer.replace_all(trimmed, 0);
            state.shell.commit_message = trimmed.to_owned();
            state.shell.active_input = ActiveInput::Commit;
        }
    }
    Ok(())
}

/// Cycles backward through commit message history or falls back to recalling `HEAD` message.
pub(super) fn cycle_message_history(state: &mut WorkbenchState) -> Result<(), String> {
    if state.shell.commit_composer.recall_history_prev(0) {
        state.shell.commit_message = state.shell.commit_composer.text().to_owned();
        state.shell.active_input = ActiveInput::Commit;
        return Ok(());
    }
    recall_last_commit_message(state)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::num::NonZeroU32;
    use std::path::Path;
    use std::process::Command;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kode_git::{DEFAULT_REPO_SCAN_DEPTH, DiffCompareMode, discover_workspace_repos};
    use kpui::prelude::WindowId;

    use super::open_selected_file_source;
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::controller::git_multi_repo::{GitMultiRepoUi, GitRepoUiEntry};
    use crate::workbench_app::emit::project::commit::tree_rows::workspace_open_path;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::messages::git_log_lsp::jump_diff_to_source;

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn init_repo(dir: &Path, file: &str, body: &str) {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        for args in [
            &["init", "--quiet", "-b", "main"][..],
            &["config", "user.name", "Kode Test"][..],
            &["config", "user.email", "test@kode.local"][..],
            &["config", "core.autocrlf", "false"][..],
        ] {
            let out = Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
            assert!(out.status.success(), "git {args:?} failed");
        }
        std::fs::write(dir.join(file), body).unwrap_or_else(|e| panic!("write: {e}"));
        for args in [&["add", file][..], &["commit", "--quiet", "-m", "init"][..]] {
            let out = Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
            assert!(out.status.success(), "git {args:?} failed");
        }
    }

    #[test]
    fn workspace_open_path_prefixes_only_active_sub_repo_entries() {
        let mut multi = GitMultiRepoUi::default();
        assert_eq!(workspace_open_path(&multi, "main.rs"), "main.rs");

        multi.active_index = Some(0);
        multi.repos.push(GitRepoUiEntry {
            index: 0,
            name: "repo-beta".to_owned(),
            relative_path: "./repo-beta/".to_owned(),
            branch: "main".to_owned(),
            color_slot: 0,
            is_active: true,
            expanded: true,
            branches: Vec::new(),
            change_count: 1,
        });
        assert_eq!(workspace_open_path(&multi, "beta.rs"), "repo-beta/beta.rs");
        assert_eq!(workspace_open_path(&multi, "src\\lib.rs"), "repo-beta/src/lib.rs");
        assert_eq!(
            workspace_open_path(&multi, "repo-beta/beta.rs"),
            "repo-beta/beta.rs"
        );
    }

    #[test]
    fn secondary_sub_repo_source_and_diff_jump_resolve_without_not_found() {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w23-multirepo-open-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let alpha = root.join("repo-alpha");
        let beta = root.join("repo-beta");
        init_repo(&alpha, "alpha.rs", "pub fn alpha() -> i32 { 1 }\n");
        init_repo(&beta, "beta.rs", "pub fn beta() -> i32 { 2 }\n");
        std::fs::write(beta.join("beta.rs"), "pub fn beta() -> i32 { 999 }\n")
            .unwrap_or_else(|e| panic!("write beta: {e}"));

        let wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
        let mut state = WorkbenchState::new(
            Rc::new(RefCell::new(wb)),
            WindowId::new(1, NonZeroU32::MIN),
        );
        let repos = discover_workspace_repos(&root, DEFAULT_REPO_SCAN_DEPTH);
        assert_eq!(repos.len(), 2);
        let beta_idx = repos
            .iter()
            .position(|r| r.dirs.worktree_root.ends_with("repo-beta"))
            .unwrap_or_else(|| panic!("missing repo-beta"));
        {
            let mut c = state.controller.borrow_mut();
            c.apply_discovered_repos(repos, Some(beta_idx), None, None);
            let _ = c.switch_active_git_repo(beta_idx);
            let repo_beta = kode_git::GitCliRepo::open(&beta)
                .unwrap_or_else(|e| panic!("open beta repo: {e}"));
            c.sync_multi_cache_from_repo(&repo_beta);
            c.git_log_mut()
                .open_diff_path("beta.rs", DiffCompareMode::IndexVsWorktree)
                .unwrap_or_else(|e| panic!("open beta diff: {e}"));
            c.sync_diff_active();
        }
        state.shell.commit_drawers.tree_nav.select_path("beta.rs");
        open_selected_file_source(&mut state).unwrap_or_else(|e| panic!("open source: {e}"));
        assert_eq!(
            state.controller.borrow().active_relative_path(),
            "repo-beta/beta.rs"
        );
        assert!(state.shell.notice.is_none());

        jump_diff_to_source(&mut state).unwrap_or_else(|e| panic!("jump diff: {e}"));
        assert_eq!(
            state.controller.borrow().active_relative_path(),
            "repo-beta/beta.rs"
        );
        assert!(state.shell.notice.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }
}
