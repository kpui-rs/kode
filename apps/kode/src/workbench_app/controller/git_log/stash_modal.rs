// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 36 controller actions for the centered Git Stash / Unstash modal and sentinel routing.

mod preview;
mod worker;

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_git::{GitCliRepo, StashEntry, list_stashes};

pub(super) use self::preview::StashPreviewPayload;
pub(super) use self::worker::{StashOpKind, StashOpPayload};
use super::GitLogController;
use super::p9w4_helpers::REF_GROUP_COLLAPSE_BASE;
use crate::workbench_app::emit::bottom::git_log::log_models::{StashDialogMode, StashModalState};
use crate::workbench_app::i18n::{tr, tr_args};

/// Sentinel payloads routed through `git_log_select_branch` for the Stash / Unstash modal.
pub(crate) const REF_STASH_CANCEL_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 40;
pub(crate) const REF_STASH_CONFIRM_PUSH_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 41;
pub(crate) const REF_STASH_TOGGLE_UNTRACKED_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 42;
pub(crate) const REF_STASH_SWITCH_TO_UNSTASH_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 43;
pub(crate) const REF_STASH_SWITCH_TO_PUSH_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 44;
pub(crate) const REF_STASH_APPLY_SELECTED_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 45;
pub(crate) const REF_STASH_POP_SELECTED_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 46;
pub(crate) const REF_STASH_DROP_SELECTED_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 47;
pub(crate) const REF_STASH_CONFIRM_DROP_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 48;
pub(crate) const REF_STASH_CANCEL_DROP_PAYLOAD: u64 = REF_GROUP_COLLAPSE_BASE + 49;
pub(crate) const REF_STASH_SELECT_BASE: u64 = REF_GROUP_COLLAPSE_BASE + 100;
const REF_STASH_SELECT_SPAN: u64 = 256;

/// Encodes selecting one stash row index in the Unstash modal list.
pub(crate) const fn ref_stash_select_payload(index: usize) -> u64 {
    REF_STASH_SELECT_BASE + index as u64
}

/// Decodes a stash row selection sentinel if within the reserved range.
pub(crate) const fn ref_stash_select_from_payload(raw: u64) -> Option<usize> {
    if raw >= REF_STASH_SELECT_BASE && raw < REF_STASH_SELECT_BASE + REF_STASH_SELECT_SPAN {
        Some((raw - REF_STASH_SELECT_BASE) as usize)
    } else {
        None
    }
}

impl GitLogController {
    /// Sentinel payload cancelling the Stash / Unstash modal.
    pub(crate) const fn ref_stash_cancel_payload() -> u64 {
        REF_STASH_CANCEL_PAYLOAD
    }

    /// Sentinel payload confirming `stash push` from the Stash modal.
    pub(crate) const fn ref_stash_confirm_push_payload() -> u64 {
        REF_STASH_CONFIRM_PUSH_PAYLOAD
    }

    /// Sentinel payload toggling `Include untracked files`.
    pub(crate) const fn ref_stash_toggle_untracked_payload() -> u64 {
        REF_STASH_TOGGLE_UNTRACKED_PAYLOAD
    }

    /// Sentinel payload switching from Push mode into the Unstash list.
    pub(crate) const fn ref_stash_switch_to_unstash_payload() -> u64 {
        REF_STASH_SWITCH_TO_UNSTASH_PAYLOAD
    }

    /// Sentinel payload switching from Unstash mode into the Push form.
    pub(crate) const fn ref_stash_switch_to_push_payload() -> u64 {
        REF_STASH_SWITCH_TO_PUSH_PAYLOAD
    }

    /// Sentinel payload applying the selected stash entry without dropping it.
    pub(crate) const fn ref_stash_apply_selected_payload() -> u64 {
        REF_STASH_APPLY_SELECTED_PAYLOAD
    }

    /// Sentinel payload popping the selected stash entry safely.
    pub(crate) const fn ref_stash_pop_selected_payload() -> u64 {
        REF_STASH_POP_SELECTED_PAYLOAD
    }

    /// Sentinel payload arming inline confirmation before dropping the selected stash entry.
    pub(crate) const fn ref_stash_drop_selected_payload() -> u64 {
        REF_STASH_DROP_SELECTED_PAYLOAD
    }

    /// Sentinel payload confirming permanent removal of the armed stash entry.
    pub(crate) const fn ref_stash_confirm_drop_payload() -> u64 {
        REF_STASH_CONFIRM_DROP_PAYLOAD
    }

    /// Sentinel payload cancelling inline drop confirmation without touching the stash list.
    pub(crate) const fn ref_stash_cancel_drop_payload() -> u64 {
        REF_STASH_CANCEL_DROP_PAYLOAD
    }

    /// Encodes selecting one stash row index in the Unstash modal list.
    pub(crate) const fn ref_stash_select_payload(index: usize) -> u64 {
        ref_stash_select_payload(index)
    }

    /// Returns the active Stash / Unstash modal state, if open.
    pub(crate) const fn stash_modal(&self) -> Option<&StashModalState> {
        self.w9.stash_modal.as_ref()
    }

    /// Opens the centered `Stash Changes…` modal targeting `repo_root`.
    pub(crate) fn open_stash_push_modal(&mut self, repo_root: PathBuf) {
        let root = self.non_empty_repo_root(repo_root);
        let repo_name = repo_display_name(&root, &self.repo_name);
        self.w9.commit_menu = None;
        self.w9.branch_menu = None;
        self.w9.stash_modal = Some(StashModalState::new_push(root, repo_name));
    }

    /// Opens the centered `Unstash Changes…` modal populated from `list_stashes`.
    pub(crate) fn open_unstash_modal(&mut self, repo_root: PathBuf) -> Result<(), String> {
        let root = self.non_empty_repo_root(repo_root);
        let repo = GitCliRepo::open(&root).map_err(|err| err.to_string())?;
        let entries = list_stashes(&repo).map_err(|err| err.to_string())?;
        let repo_name = repo_display_name(&root, &self.repo_name);
        self.w9.commit_menu = None;
        self.w9.branch_menu = None;
        self.w9.stash_modal = Some(StashModalState::new_unstash(root, repo_name, entries));
        self.request_selected_stash_preview();
        Ok(())
    }

    /// Closes the Stash / Unstash modal without modifying the repository.
    pub(crate) fn cancel_stash_modal(&mut self) {
        self.w9.stash_modal = None;
    }

    /// Appends printable text to the stash message input when in `Push` mode.
    pub(crate) fn stash_modal_push_text(&mut self, text: &str) {
        if let Some(modal) = self.w9.stash_modal.as_mut()
            && let StashDialogMode::Push { message, error, .. } = &mut modal.mode
        {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if !filtered.is_empty() {
                message.push_str(&filtered);
                *error = None;
            }
        }
    }

    /// Removes the last character from the stash message input when in `Push` mode.
    pub(crate) fn stash_modal_pop_char(&mut self) {
        if let Some(modal) = self.w9.stash_modal.as_mut()
            && let StashDialogMode::Push { message, error, .. } = &mut modal.mode
        {
            message.pop();
            *error = None;
        }
    }

    /// Toggles `Include untracked files` inside the open Stash Changes modal.
    pub(crate) fn stash_modal_toggle_untracked(&mut self) {
        if let Some(modal) = self.w9.stash_modal.as_mut()
            && let StashDialogMode::Push {
                include_untracked, ..
            } = &mut modal.mode
        {
            *include_untracked = !*include_untracked;
        }
    }

    /// Switches an open Push modal directly into the Unstash list for the same repository.
    pub(crate) fn stash_modal_switch_to_unstash(&mut self) {
        let Some(root) = self.w9.stash_modal.as_ref().map(|m| m.repo_root.clone()) else {
            return;
        };
        if let Err(err) = self.open_unstash_modal(root) {
            self.async_git.pending_notices.push_back(err);
        }
    }

    /// Switches an open Unstash modal directly into the Stash Changes form.
    pub(crate) fn stash_modal_switch_to_push(&mut self) {
        let Some(root) = self.w9.stash_modal.as_ref().map(|m| m.repo_root.clone()) else {
            return;
        };
        self.open_stash_push_modal(root);
    }

    /// Selects a row inside the open Unstash list modal, clamped to valid bounds.
    pub(crate) fn stash_modal_select_index(&mut self, index: usize) {
        let should_reload = if let Some(modal) = self.w9.stash_modal.as_mut()
            && let StashDialogMode::Unstash {
                entries,
                selected_index,
                error,
                preview,
                confirm_drop_selector,
                ..
            } = &mut modal.mode
            && !entries.is_empty()
        {
            let target = index.min(entries.len() - 1);
            let changed = *selected_index != target;
            *selected_index = target;
            *error = None;
            *confirm_drop_selector = None;
            changed
                || matches!(
                    preview,
                    crate::workbench_app::emit::bottom::git_log::log_models::StashPreviewState::Idle
                )
        } else {
            false
        };
        if should_reload {
            self.request_selected_stash_preview();
        }
    }

    /// Moves selection up or down inside the open Unstash list modal.
    pub(crate) fn stash_modal_move_selection(&mut self, delta: isize) {
        let target = if let Some(modal) = self.w9.stash_modal.as_ref()
            && let StashDialogMode::Unstash {
                entries,
                selected_index,
                ..
            } = &modal.mode
            && !entries.is_empty()
        {
            Some(selected_index.saturating_add_signed(delta).min(entries.len() - 1))
        } else {
            None
        };
        if let Some(idx) = target {
            self.stash_modal_select_index(idx);
        }
    }

    /// Dispatches `stash push` asynchronously from the open Push modal and closes the dialog.
    pub(crate) fn confirm_stash_push_async(&mut self) -> Result<String, String> {
        let Some(modal) = self.w9.stash_modal.take() else {
            return Err(tr("git-stash-modal-none-selected"));
        };
        let StashDialogMode::Push {
            message,
            include_untracked,
            ..
        } = modal.mode
        else {
            self.w9.stash_modal = Some(modal);
            return Err(tr("git-stash-modal-none-selected"));
        };
        self.spawn_stash_op(
            modal.repo_root,
            StashOpKind::Push {
                message,
                include_untracked,
            },
            "git stash push",
        )?;
        Ok(tr("git-stash-bg-push"))
    }

    /// Dispatches popping `stash@{0}` asynchronously from the Command Palette.
    pub(crate) fn pop_latest_stash_async(&mut self, repo_root: PathBuf) -> Result<String, String> {
        let root = self.non_empty_repo_root(repo_root);
        self.spawn_stash_op(root, StashOpKind::PopLatest, "git stash pop")?;
        Ok(tr_args(
            "git-stash-bg-pop",
            &[("selector", ArgValue::Str("stash@{0}"))],
        ))
    }

    /// Dispatches applying the selected entry in the open Unstash modal without dropping it.
    pub(crate) fn apply_selected_stash_async(&mut self) -> Result<String, String> {
        let (root, entry) = self.selected_unstash_target()?;
        self.cancel_drop_confirm();
        let selector = entry.selector.clone();
        self.spawn_stash_op(
            root,
            StashOpKind::Apply {
                index: entry.index,
                selector: selector.clone(),
            },
            "git stash apply",
        )?;
        Ok(tr_args(
            "git-stash-bg-apply",
            &[("selector", ArgValue::Str(&selector))],
        ))
    }

    /// Dispatches popping the selected entry in the open Unstash modal safely.
    pub(crate) fn pop_selected_stash_async(&mut self) -> Result<String, String> {
        let (root, entry) = self.selected_unstash_target()?;
        self.cancel_drop_confirm();
        let selector = entry.selector.clone();
        self.spawn_stash_op(
            root,
            StashOpKind::Pop {
                index: entry.index,
                selector: selector.clone(),
            },
            "git stash pop",
        )?;
        Ok(tr_args(
            "git-stash-bg-pop",
            &[("selector", ArgValue::Str(&selector))],
        ))
    }

    /// Arms explicit inline confirmation for dropping the selected stash without mutating Git.
    pub(crate) fn arm_drop_selected_stash(&mut self) -> Result<(), String> {
        let (_, entry) = self.selected_unstash_target()?;
        if let Some(modal) = self.w9.stash_modal.as_mut()
            && let StashDialogMode::Unstash {
                confirm_drop_selector,
                error,
                ..
            } = &mut modal.mode
        {
            *confirm_drop_selector = Some(entry.selector);
            *error = None;
        }
        Ok(())
    }

    /// Clears any armed destructive drop confirmation while keeping the Unstash modal open.
    pub(crate) fn cancel_drop_confirm(&mut self) {
        if let Some(modal) = self.w9.stash_modal.as_mut()
            && let StashDialogMode::Unstash {
                confirm_drop_selector,
                ..
            } = &mut modal.mode
        {
            *confirm_drop_selector = None;
        }
    }

    /// Dispatches dropping the selected stash only when inline confirmation matches its selector.
    pub(crate) fn confirm_drop_selected_stash_async(&mut self) -> Result<String, String> {
        let (root, entry) = self.selected_unstash_target()?;
        let armed = self
            .w9
            .stash_modal
            .as_ref()
            .is_some_and(|m| m.is_confirming_drop(&entry.selector));
        if !armed {
            return Err(tr("git-stash-modal-none-selected"));
        }
        self.cancel_drop_confirm();
        let selector = entry.selector.clone();
        self.spawn_stash_op(
            root,
            StashOpKind::Drop {
                index: entry.index,
                selector: selector.clone(),
            },
            "git stash drop",
        )?;
        Ok(tr_args(
            "git-stash-bg-drop",
            &[("selector", ArgValue::Str(&selector))],
        ))
    }

    /// Routes Wave 36 Stash / Unstash modal sentinel payloads through `git_log_select_branch`.
    pub(super) fn handle_stash_sentinel_payload(&mut self, raw: u64) -> bool {
        if let Some(idx) = ref_stash_select_from_payload(raw) {
            self.stash_modal_select_index(idx);
            return true;
        }
        match raw {
            REF_STASH_CANCEL_PAYLOAD => self.cancel_stash_modal(),
            REF_STASH_TOGGLE_UNTRACKED_PAYLOAD => self.stash_modal_toggle_untracked(),
            REF_STASH_SWITCH_TO_UNSTASH_PAYLOAD => self.stash_modal_switch_to_unstash(),
            REF_STASH_SWITCH_TO_PUSH_PAYLOAD => self.stash_modal_switch_to_push(),
            REF_STASH_CONFIRM_PUSH_PAYLOAD => {
                let res = self.confirm_stash_push_async();
                self.push_stash_result(res);
            }
            REF_STASH_APPLY_SELECTED_PAYLOAD => {
                let res = self.apply_selected_stash_async();
                self.push_stash_result(res);
            }
            REF_STASH_POP_SELECTED_PAYLOAD => {
                let res = self.pop_selected_stash_async();
                self.push_stash_result(res);
            }
            REF_STASH_DROP_SELECTED_PAYLOAD => {
                if let Err(err) = self.arm_drop_selected_stash() {
                    self.async_git.pending_notices.push_back(err);
                }
            }
            REF_STASH_CONFIRM_DROP_PAYLOAD => {
                let res = self.confirm_drop_selected_stash_async();
                self.push_stash_result(res);
            }
            REF_STASH_CANCEL_DROP_PAYLOAD => self.cancel_drop_confirm(),
            _ => return false,
        }
        true
    }

    fn push_stash_result(&mut self, res: Result<String, String>) {
        match res {
            Ok(notice) | Err(notice) => self.async_git.pending_notices.push_back(notice),
        }
    }

    fn selected_unstash_target(&self) -> Result<(PathBuf, StashEntry), String> {
        let modal = self
            .w9
            .stash_modal
            .as_ref()
            .ok_or_else(|| tr("git-stash-modal-none-selected"))?;
        let entry = modal
            .selected_entry()
            .ok_or_else(|| tr("git-stash-modal-none-selected"))?;
        Ok((modal.repo_root.clone(), entry.clone()))
    }

    fn non_empty_repo_root(&self, repo_root: PathBuf) -> PathBuf {
        if repo_root.as_os_str().is_empty() {
            self.current_repo_root()
        } else {
            repo_root
        }
    }
}

fn repo_display_name(root: &std::path::Path, fallback: &str) -> String {
    root.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}
