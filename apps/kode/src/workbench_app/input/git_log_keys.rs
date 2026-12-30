// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 25 Git Log keyboard shortcuts (`Ctrl+Alt+Shift+C`, `F2`, `Ctrl+Alt+N`, `Left`, `Right`)
//! and modal key/text routing for Reset Current Branch and `Edit Commit Message…` (`F2`).

use kode_core::i18n::ArgValue;
use kpui::platform::PlatformCommand;

use super::{MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_BACK, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT};
use crate::workbench_app::controller::CommitMenuExecution;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PopupKind;

const VK_C: u32 = 0x43;
const VK_N: u32 = 0x4E;
const VK_F2: u32 = 0x71;
const VK_UP_KEY: u32 = 0x26;
const VK_DOWN_KEY: u32 = 0x28;

/// Handles Git Log list keyboard shortcuts when `PanelId::Git` owns focus.
///
/// Zero collision with editor/explorer shortcuts because routing only dispatches here when
/// `InputTarget::Panel(PanelId::Git)` is active.
pub(super) fn handle_git_log_panel_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
) -> Option<bool> {
    if virtual_key == VK_C && exact == (MOD_CONTROL | MOD_ALT | MOD_SHIFT) {
        let oid = state
            .controller
            .try_borrow()
            .ok()
            .and_then(|c| c.git_log().selected_commit_oid());
        if let Some(text) = oid {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            let item = tr("git-copy-hash-label");
            state.shell.notice = Some(tr_args(
                "git-copied-item",
                &[("label", ArgValue::Str(&item))],
            ));
            return Some(true);
        }
        return Some(false);
    }
    if virtual_key == VK_F2 && exact == 0 {
        let res = state
            .controller
            .try_borrow_mut()
            .ok()
            .and_then(|mut c| {
                let handle = c.git_log().selected_handle_for_ui()?;
                Some(c.git_log_mut().open_reword_prompt_for(handle))
            });
        match res {
            Some(Ok(())) => return Some(true),
            Some(Err(err)) => {
                state.shell.notice = Some(err);
                return Some(true);
            }
            None => return Some(false),
        }
    }
    if virtual_key == VK_N && exact == (MOD_CONTROL | MOD_ALT) {
        return Some(open_new_branch_for_selected_commit(state));
    }
    if (exact & (MOD_CONTROL | MOD_ALT | MOD_META | MOD_SHIFT)) == 0 {
        if virtual_key == VK_LEFT {
            let outcome = state.controller.try_borrow_mut().ok().and_then(|mut c| {
                let handle = c.git_log().selected_handle_for_ui()?;
                Some(c.git_log_mut().go_to_child_commit(handle))
            });
            if let Some(Err(err)) = outcome {
                state.shell.notice = Some(err);
            }
            return Some(true);
        }
        if virtual_key == VK_RIGHT {
            let outcome = state.controller.try_borrow_mut().ok().and_then(|mut c| {
                let handle = c.git_log().selected_handle_for_ui()?;
                Some(c.git_log_mut().go_to_parent_commit(handle))
            });
            if let Some(Err(err)) = outcome {
                state.shell.notice = Some(err);
            }
            return Some(true);
        }
    }
    None
}

/// Opens the focused `New Branch` form pre-targeted at the currently selected commit.
fn open_new_branch_for_selected_commit(state: &mut WorkbenchState) -> bool {
    let selected = state.controller.try_borrow().ok().and_then(|c| {
        let log = c.git_log();
        let oid = log.selected_commit_oid()?;
        let repo = log.selected_handle_for_ui().map(|h| log.commit_repo_root_for(h));
        Some((oid, repo))
    });
    let Some((target_oid, target_repo)) = selected else {
        return false;
    };
    let short_oid: String = target_oid.chars().take(7).collect();
    state.shell.open_popup = Some(PopupKind::Branch);
    state.shell.new_branch_name.clear();
    state.shell.new_branch_open = true;
    state.shell.new_branch_error = None;
    state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::NewBranch;
    state.shell.w6.pending_branch_base = Some((target_oid, short_oid.clone()));
    state.shell.w6.pending_branch_base_repo = target_repo.filter(|p| !p.as_os_str().is_empty());
    state.shell.notice = Some(tr_args(
        "git-create-branch-from",
        &[("short", ArgValue::Str(&short_oid))],
    ));
    true
}

/// Handles `KeyInput` for the unified Reset Current Branch modal and `Edit Commit Message…` modal.
pub(super) fn handle_git_log_modal_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
) -> Option<bool> {
    let (reset_open, reword_open, stash_open) = state
        .controller
        .try_borrow()
        .ok()
        .map_or((false, false, false), |c| {
            let log = c.git_log();
            (
                log.reset_modal().is_some(),
                log.reword_prompt().is_some(),
                log.stash_modal().is_some(),
            )
        });
    if stash_open {
        handle_stash_modal_key(state, virtual_key);
        return Some(true);
    }
    if reset_open {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            match virtual_key {
                VK_ESCAPE => c.git_log_mut().cancel_reset_modal(),
                VK_RETURN => match c.git_log_mut().confirm_reset_modal() {
                    Ok(CommitMenuExecution::Completed { notice })
                    | Ok(CommitMenuExecution::Rejected { reason: notice }) => {
                        if !notice.is_empty() {
                            state.shell.notice = Some(notice);
                        }
                        c.request_git_async_refresh();
                    }
                    Err(err) => state.shell.notice = Some(err),
                    _ => {}
                },
                _ => {}
            }
        }
        return Some(true);
    }
    if reword_open {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            match virtual_key {
                VK_ESCAPE => c.git_log_mut().cancel_reword_prompt(),
                VK_BACK => c.git_log_mut().reword_prompt_pop_char(),
                VK_RETURN => match c.git_log_mut().confirm_reword_prompt() {
                    Ok(notice) => {
                        state.shell.notice = Some(notice);
                        c.request_git_async_refresh();
                    }
                    Err(err) => state.shell.notice = Some(err),
                },
                _ => {}
            }
        }
        return Some(true);
    }
    None
}

/// Handles `TextInput` for the `Edit Commit Message…` (`F2`) reword and Stash modals.
pub(super) fn handle_git_log_modal_text(state: &mut WorkbenchState, text: &str) -> bool {
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    if c.git_log().stash_modal().is_some() {
        c.git_log_mut().stash_modal_push_text(text);
        return true;
    }
    if c.git_log().reword_prompt().is_none() {
        return false;
    }
    c.git_log_mut().reword_prompt_push_text(text);
    true
}

fn handle_stash_modal_key(state: &mut WorkbenchState, virtual_key: u32) {
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return;
    };
    let is_push = matches!(
        c.git_log().stash_modal().map(|m| &m.mode),
        Some(crate::workbench_app::emit::bottom::git_log::log_models::StashDialogMode::Push { .. })
    );
    match virtual_key {
        VK_ESCAPE => c.git_log_mut().cancel_stash_modal(),
        VK_BACK if is_push => c.git_log_mut().stash_modal_pop_char(),
        VK_UP_KEY if !is_push => c.git_log_mut().stash_modal_move_selection(-1),
        VK_DOWN_KEY if !is_push => c.git_log_mut().stash_modal_move_selection(1),
        VK_RETURN if is_push => match c.git_log_mut().confirm_stash_push_async() {
            Ok(notice) | Err(notice) => state.shell.notice = Some(notice),
        },
        VK_RETURN => match c.git_log_mut().pop_selected_stash_async() {
            Ok(notice) | Err(notice) => state.shell.notice = Some(notice),
        },
        _ => {}
    }
}

/// Handles `KeyInput` inside the open `User` or `Paths` Git Log filter popover without trapping shortcuts.
pub(super) fn handle_git_log_filter_popover_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
) -> bool {
    if (exact & (MOD_CONTROL | MOD_ALT | MOD_META)) != 0 {
        return false;
    }
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    let dropdown = c.git_log().active_filter_dropdown();
    if !matches!(
        dropdown,
        crate::workbench_app::emit::bottom::git_log::log_models::GitLogFilterDropdown::Author
            | crate::workbench_app::emit::bottom::git_log::log_models::GitLogFilterDropdown::Path
    ) {
        return false;
    }
    match virtual_key {
        VK_BACK => c.git_log_mut().filter_popover_pop_char(),
        VK_RETURN => c.git_log_mut().apply_filter_popover_query_async(),
        _ => false,
    }
}

/// Handles `TextInput` inside the open `User` or `Paths` Git Log filter popover.
pub(super) fn handle_git_log_filter_popover_text(state: &mut WorkbenchState, text: &str) -> bool {
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    c.git_log_mut().filter_popover_push_text(text)
}
