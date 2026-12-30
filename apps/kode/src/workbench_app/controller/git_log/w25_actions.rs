// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 25 Git Log controller actions: unified Reset Current Branch modal, real patch creation,
//! guarded `Undo Commit…` on HEAD, `Edit Commit Message…` (`F2`) reword modal, and child/parent
//! commit graph navigation.

use std::path::{Path, PathBuf};

use kode_core::i18n::ArgValue;
use kode_git::{CommitHandle, GitCliRepo, detect_repo_op_state};

use super::GitLogController;
use super::context_menu::{CommitMenuExecution, create_pre_reset_backup_ref};
use super::w25_helpers::{
    CommitUndoTarget, REF_CANCEL_RESET_MODAL_PAYLOAD, REF_CANCEL_REWORD_PROMPT_PAYLOAD,
    REF_CONFIRM_RESET_MODAL_PAYLOAD, REF_CONFIRM_REWORD_PROMPT_PAYLOAD, create_patch_file,
    ref_select_reset_mode_payload, resolve_repo_branch_label, validate_undo_head_commit,
};
use crate::workbench_app::emit::bottom::git_log::log_models::{
    CommitContextMenuState, CommitMenuAction, ResetBranchModalState, ResetMode, RewordPromptState,
    TagPromptState,
};
use crate::workbench_app::i18n::{tr, tr_args};

impl GitLogController {
    /// Sentinel payload cancelling the unified Reset Current Branch modal.
    pub(crate) const fn ref_cancel_reset_modal_payload() -> u64 {
        REF_CANCEL_RESET_MODAL_PAYLOAD
    }

    /// Sentinel payload confirming the unified Reset Current Branch modal.
    pub(crate) const fn ref_confirm_reset_modal_payload() -> u64 {
        REF_CONFIRM_RESET_MODAL_PAYLOAD
    }

    /// Sentinel payload cancelling the `Edit Commit Message…` (`F2`) reword modal.
    pub(crate) const fn ref_cancel_reword_prompt_payload() -> u64 {
        REF_CANCEL_REWORD_PROMPT_PAYLOAD
    }

    /// Sentinel payload confirming the `Edit Commit Message…` (`F2`) reword modal.
    pub(crate) const fn ref_confirm_reword_prompt_payload() -> u64 {
        REF_CONFIRM_REWORD_PROMPT_PAYLOAD
    }

    /// Encodes selecting one `ResetMode` radio option inside the Reset modal.
    pub(crate) const fn ref_select_reset_mode_payload(mode_raw: u64) -> u64 {
        ref_select_reset_mode_payload(mode_raw)
    }

    /// Returns the active unified Reset Current Branch modal state, if open.
    pub(crate) const fn reset_modal(&self) -> Option<&ResetBranchModalState> {
        self.w9.reset_modal.as_ref()
    }

    /// Returns the active `Edit Commit Message…` (`F2`) reword modal state, if open.
    pub(crate) const fn reword_prompt(&self) -> Option<&RewordPromptState> {
        self.w9.reword_prompt.as_ref()
    }

    /// Returns `true` if `handle` is currently pointed to by `HEAD` in the loaded snapshot.
    pub(crate) fn is_commit_head(&self, handle: CommitHandle) -> bool {
        let Some(commit) = self.paginator.commits().iter().find(|c| c.handle == handle) else {
            return false;
        };
        let head_target = self
            .refs
            .iter()
            .find(|r| r.kind == kode_git::GitRefKind::Head)
            .and_then(|r| r.target.as_ref());
        head_target.is_some_and(|oid| oid == &commit.oid)
            || commit
                .refs
                .iter()
                .any(|r| r == "HEAD" || r.starts_with("HEAD -> "))
    }

    /// Finds the first loaded commit whose parent list includes `handle`'s OID.
    pub(crate) fn find_child_commit_handle(&self, handle: CommitHandle) -> Option<CommitHandle> {
        let target_oid = self.paginator.handles().resolve(handle)?;
        self.paginator
            .commits()
            .iter()
            .find(|commit| commit.parents.iter().any(|p| p == target_oid))
            .map(|commit| commit.handle)
    }

    /// Finds the loaded commit matching `handle`'s first parent OID.
    pub(crate) fn find_parent_commit_handle(&self, handle: CommitHandle) -> Option<CommitHandle> {
        let commit = self.paginator.commits().iter().find(|c| c.handle == handle)?;
        let parent_oid = commit.parents.first()?;
        self.paginator.handles().handle_of(parent_oid)
    }

    /// Returns the display name for the repository owning `handle`.
    pub(super) fn commit_repo_name_for(&self, handle: CommitHandle) -> String {
        self.e4
            .commit_repos
            .get(&handle)
            .map(|meta| meta.name.clone())
            .unwrap_or_else(|| self.repo_name.clone())
    }

    /// Opens the unified `Reset Current Branch to Here…` modal for `target_oid`.
    pub(super) fn open_reset_branch_modal_for(
        &mut self,
        target_root: PathBuf,
        repo_name: String,
        target_oid: String,
        short_oid: String,
        subject: String,
    ) -> Result<(), String> {
        let repo = GitCliRepo::open(&target_root).map_err(|e| e.to_string())?;
        let op = detect_repo_op_state(&repo);
        if !op.is_normal() {
            return Err(tr_args(
                "git-w25-reset-busy",
                &[("op", ArgValue::Str(op.label()))],
            ));
        }
        let branch_name = resolve_repo_branch_label(&repo);
        let guard = super::context_menu::capture_destructive_reset_guard(
            &repo,
            &target_oid,
            &short_oid,
            self.w9.repo_gen,
        );
        self.w9.reset_modal = Some(ResetBranchModalState {
            target_oid,
            short_oid,
            subject,
            branch_name,
            repo_name,
            repo_root: target_root,
            repo_gen: self.w9.repo_gen,
            mode: ResetMode::Mixed,
            affected_paths: guard.affected_paths,
            untracked_paths: guard.untracked_paths,
            backup_note: guard.backup_note,
        });
        Ok(())
    }

    /// Selects a `ResetMode` strategy inside the open Reset Current Branch modal.
    pub(crate) fn select_reset_mode(&mut self, mode: ResetMode) {
        if let Some(modal) = self.w9.reset_modal.as_mut() {
            modal.mode = mode;
        }
    }

    /// Dismisses the unified Reset Current Branch modal without modifying the repository.
    pub(crate) fn cancel_reset_modal(&mut self) {
        self.w9.reset_modal = None;
    }

    /// Executes the selected `ResetMode` strategy against the target commit's owning repo.
    pub(crate) fn confirm_reset_modal(&mut self) -> Result<CommitMenuExecution, String> {
        let Some(modal) = self.w9.reset_modal.take() else {
            return Err(tr("git-reset-none-pending"));
        };
        if modal.repo_gen != self.w9.repo_gen {
            return Err(tr_args(
                "git-reset-stale-repo",
                &[
                    ("expected", ArgValue::Int(modal.repo_gen as i64)),
                    ("current", ArgValue::Int(self.w9.repo_gen as i64)),
                ],
            ));
        }
        let target_root = self.ensure_non_empty_repo_root(&modal.repo_root);
        let target_repo = GitCliRepo::open(&target_root).map_err(|e| e.to_string())?;
        let op = detect_repo_op_state(&target_repo);
        if !op.is_normal() {
            return Err(tr_args(
                "git-w25-reset-busy",
                &[("op", ArgValue::Str(op.label()))],
            ));
        }
        let (label, pending_notice, success_notice, backup_ref) = match modal.mode {
            ResetMode::Soft => (
                "git-w22-reset-soft-label",
                tr_args("git-w22-reset-soft-bg", &[("short", ArgValue::Str(&modal.short_oid))]),
                tr_args("git-w22-reset-soft-done", &[("short", ArgValue::Str(&modal.short_oid))]),
                None,
            ),
            ResetMode::Mixed => (
                "git-reset-mixed-label",
                tr_args("git-reset-mixed-bg", &[("short", ArgValue::Str(&modal.short_oid))]),
                tr_args("git-reset-mixed-done", &[("short", ArgValue::Str(&modal.short_oid))]),
                None,
            ),
            ResetMode::Keep => (
                "git-w25-reset-keep-label",
                tr_args("git-w25-reset-keep-bg", &[("short", ArgValue::Str(&modal.short_oid))]),
                tr_args("git-w25-reset-keep-done", &[("short", ArgValue::Str(&modal.short_oid))]),
                None,
            ),
            ResetMode::Hard => {
                let backup = create_pre_reset_backup_ref(&target_repo)?;
                let args = [
                    ("short", ArgValue::Str(&modal.short_oid)),
                    ("ref", ArgValue::Str(&backup)),
                ];
                (
                    "git-reset-hard-label",
                    tr_args("git-reset-hard-bg", &args),
                    tr_args("git-reset-hard-done", &args),
                    Some(backup),
                )
            }
        };
        let cmd_args = vec![
            "reset".to_owned(),
            modal.mode.flag().to_owned(),
            modal.target_oid,
        ];
        self.spawn_menu_op_in_repo(
            target_root,
            cmd_args,
            label,
            success_notice,
            false,
            backup_ref,
        )?;
        Ok(CommitMenuExecution::Completed {
            notice: pending_notice,
        })
    }

    /// Handles Wave 25 direct commit context menu actions before falling back to `plan_menu_action`.
    pub(super) fn try_execute_w25_menu_action(
        &mut self,
        menu: &CommitContextMenuState,
        action: CommitMenuAction,
        target_root: PathBuf,
        repo_gen: u64,
    ) -> Option<Result<CommitMenuExecution, String>> {
        match action {
            CommitMenuAction::CreatePatch => {
                Some(self.execute_create_patch(&target_root, &menu.oid, menu.has_parent))
            }
            CommitMenuAction::CompareWithLocal => {
                let res = self.open_commit_diff_with_local(menu.handle).map(|path| {
                    CommitMenuExecution::Completed {
                        notice: tr_args("git-w22-diff-local-opened", &[("path", ArgValue::Str(&path))]),
                    }
                });
                Some(res)
            }
            CommitMenuAction::ResetBranch => {
                let res = self
                    .open_reset_branch_modal_for(
                        target_root,
                        menu.repo_name.clone(),
                        menu.oid.clone(),
                        menu.short_oid.clone(),
                        menu.subject.clone(),
                    )
                    .map(|()| CommitMenuExecution::Completed {
                        notice: tr("git-w25-reset-modal-title"),
                    });
                Some(res)
            }
            CommitMenuAction::UndoCommit => Some(self.execute_undo_commit(
                target_root,
                &menu.short_oid,
                CommitUndoTarget {
                    is_head: menu.is_head,
                    has_parent: menu.has_parent,
                    repo_gen,
                },
            )),
            CommitMenuAction::EditCommitMessage => {
                let res = self.open_reword_prompt_for(menu.handle).map(|()| {
                    CommitMenuExecution::Completed {
                        notice: tr_args(
                            "git-w25-reword-title",
                            &[("short", ArgValue::Str(&menu.short_oid))],
                        ),
                    }
                });
                Some(res)
            }
            CommitMenuAction::NewTag => {
                self.w9.tag_prompt = Some(TagPromptState {
                    target_oid: menu.oid.clone(),
                    short_oid: menu.short_oid.clone(),
                    repo_root: target_root,
                    repo_gen,
                    input: String::new(),
                    error: None,
                });
                Some(Ok(CommitMenuExecution::Completed {
                    notice: tr_args(
                        "git-w22-tag-prompt-title",
                        &[("short", ArgValue::Str(&menu.short_oid))],
                    ),
                }))
            }
            CommitMenuAction::GoToChild => Some(
                self.go_to_child_commit(menu.handle)
                    .map(|()| CommitMenuExecution::Completed { notice: String::new() }),
            ),
            CommitMenuAction::GoToParent => Some(
                self.go_to_parent_commit(menu.handle)
                    .map(|()| CommitMenuExecution::Completed { notice: String::new() }),
            ),
            _ => None,
        }
    }

    /// Runs `git reset --soft HEAD~1` safely on the owning repo when `is_head` and non-root.
    pub(super) fn execute_undo_commit(
        &mut self,
        target_root: PathBuf,
        short_oid: &str,
        target: CommitUndoTarget,
    ) -> Result<CommitMenuExecution, String> {
        let repo = GitCliRepo::open(&target_root).map_err(|e| e.to_string())?;
        validate_undo_head_commit(&repo, target)?;
        let args = vec![
            "reset".to_owned(),
            "--soft".to_owned(),
            "HEAD~1".to_owned(),
        ];
        let short_arg = [("short", ArgValue::Str(short_oid))];
        self.spawn_menu_op_in_repo(
            target_root,
            args,
            "git-w25-undo-label",
            tr_args("git-w25-undo-done", &short_arg),
            false,
            None,
        )?;
        Ok(CommitMenuExecution::Completed {
            notice: tr_args("git-w25-undo-bg", &short_arg),
        })
    }

    /// Generates a real patch file under `.kode/patches/` for the selected commit and copies its path.
    pub(super) fn execute_create_patch(
        &self,
        target_root: &Path,
        oid: &str,
        has_parent: bool,
    ) -> Result<CommitMenuExecution, String> {
        let repo = GitCliRepo::open(target_root).map_err(|e| e.to_string())?;
        let patch_path = create_patch_file(&repo, oid, has_parent)?;
        let path_text = patch_path.to_string_lossy().replace('\\', "/");
        Ok(CommitMenuExecution::CopiedToClipboard {
            label: "git-w25-patch-created",
            text: path_text,
        })
    }

    /// Opens the `Edit Commit Message…` (`F2`) reword prompt when the commit is HEAD.
    pub(crate) fn open_reword_prompt_for(
        &mut self,
        handle: CommitHandle,
    ) -> Result<(), String> {
        let Some(commit) = self.paginator.commits().iter().find(|c| c.handle == handle) else {
            return Err(tr("git-commit-not-in-list"));
        };
        if !self.is_commit_head(handle) {
            return Err(tr("git-w25-reword-not-head"));
        }
        let target_root = self.commit_repo_root_for(handle);
        let initial = self
            .async_git
            .head_meta
            .full_message
            .clone()
            .filter(|msg| !msg.trim().is_empty())
            .unwrap_or_else(|| commit.subject.clone());
        self.w9.commit_menu = None;
        self.w9.reword_prompt = Some(RewordPromptState {
            target_oid: commit.oid.as_str().to_owned(),
            short_oid: commit.short_oid.clone(),
            repo_root: target_root,
            repo_gen: self.w9.repo_gen,
            input: initial,
            error: None,
        });
        Ok(())
    }

    /// Appends printable text into the active reword prompt input.
    pub(crate) fn reword_prompt_push_text(&mut self, text: &str) {
        if let Some(prompt) = self.w9.reword_prompt.as_mut() {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if !filtered.is_empty() {
                prompt.input.push_str(&filtered);
                prompt.error = None;
            }
        }
    }

    /// Removes the last character from the active reword prompt input.
    pub(crate) fn reword_prompt_pop_char(&mut self) {
        if let Some(prompt) = self.w9.reword_prompt.as_mut() {
            prompt.input.pop();
            prompt.error = None;
        }
    }

    /// Dismisses the `Edit Commit Message…` (`F2`) reword modal without amending.
    pub(crate) fn cancel_reword_prompt(&mut self) {
        self.w9.reword_prompt = None;
    }

    /// Validates and runs `git commit --amend -m <msg>` on the owning repository.
    pub(crate) fn confirm_reword_prompt(&mut self) -> Result<String, String> {
        let Some(mut prompt) = self.w9.reword_prompt.take() else {
            return Err(tr("git-w25-reword-empty"));
        };
        let message = prompt.input.trim().to_owned();
        if message.is_empty() {
            let err = tr("git-w25-reword-empty");
            prompt.error = Some(err.clone());
            self.w9.reword_prompt = Some(prompt);
            return Err(err);
        }
        let target_root = self.ensure_non_empty_repo_root(&prompt.repo_root);
        let short_arg = [("short", ArgValue::Str(&prompt.short_oid))];
        self.spawn_menu_op_in_repo(
            target_root,
            vec!["commit".to_owned(), "--amend".to_owned(), "-m".to_owned(), message],
            "git-w25-reword-label",
            tr_args("git-w25-reword-done", &short_arg),
            false,
            None,
        )?;
        Ok(tr_args("git-w25-reword-bg", &short_arg))
    }

    /// Navigates selection to the child commit of `handle` in the loaded graph.
    pub(crate) fn go_to_child_commit(&mut self, handle: CommitHandle) -> Result<(), String> {
        let Some(child) = self.find_child_commit_handle(handle) else {
            return Err(tr("git-w25-nav-no-child"));
        };
        self.scroll_handle_into_view(child);
        self.select_commit_async(child, 0);
        Ok(())
    }

    /// Navigates selection to the first parent commit of `handle` in the loaded graph.
    pub(crate) fn go_to_parent_commit(&mut self, handle: CommitHandle) -> Result<(), String> {
        let Some(parent) = self.find_parent_commit_handle(handle) else {
            return Err(tr("git-w25-nav-no-parent"));
        };
        self.scroll_handle_into_view(parent);
        self.select_commit_async(parent, 0);
        Ok(())
    }

    /// Returns the full OID string of the currently selected commit, if any.
    pub(crate) fn selected_commit_oid(&self) -> Option<String> {
        let handle = self.selected_handle?;
        self.paginator.handles().resolve(handle).map(|oid| oid.as_str().to_owned())
    }

    fn scroll_handle_into_view(&mut self, handle: CommitHandle) {
        if let Some(index) = self
            .paginator
            .commits()
            .iter()
            .position(|c| c.handle == handle)
        {
            let window = Self::default_page_rows();
            if index < self.graph_scroll_offset || index >= self.graph_scroll_offset + window {
                self.graph_scroll_offset = index;
            }
        }
    }

    fn ensure_non_empty_repo_root(&self, root: &Path) -> PathBuf {
        if root.as_os_str().is_empty() {
            self.current_repo_root()
        } else {
            root.to_path_buf()
        }
    }
}
