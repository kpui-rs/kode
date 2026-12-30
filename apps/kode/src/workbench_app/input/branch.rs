// @author kongweiguang

//! Keyboard and text routing for the Branch popup filter, inline forms, and row cursor.

use crate::workbench_app::controller::git_commit::branch_ops::ui::BranchInlineForm;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions;
use crate::workbench_app::controller::git_commit::reduce_git_commit_message;
use crate::workbench_app::emit::overlays::branch_actions::nav::{
    NavTarget, QuickActionId, collect_nav_targets,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, PopupKind};

const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const VK_MENU: u32 = 0x12;

/// Keeps `branch_alt_held` synchronized with live `Alt` key state while the Branch popup is open.
pub(super) fn sync_branch_alt_state(
    state: &mut WorkbenchState,
    virtual_key: u32,
    pressed: bool,
    modifiers: u16,
    mod_alt: u16,
) -> bool {
    let next = if virtual_key == VK_MENU {
        pressed
    } else {
        modifiers & mod_alt != 0
    };
    let changed = state.shell.w6.branch_alt_held != next;
    state.shell.w6.branch_alt_held = next;
    changed && state.shell.open_popup == Some(PopupKind::Branch)
}

/// Handles Escape, Backspace, Tab, Enter, and row navigation while `PopupKind::Branch` is active.
pub(super) fn handle_branch_popup_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    if state.shell.open_popup != Some(PopupKind::Branch) {
        return false;
    }
    if state.shell.branch_flow.inline_form.is_some() {
        return handle_inline_form_key(state, virtual_key);
    }
    match virtual_key {
        VK_ESCAPE => handle_escape_key(state),
        VK_BACK => match state.shell.active_input {
            ActiveInput::NewBranch => {
                state.shell.new_branch_error = None;
                state.shell.new_branch_name.pop().is_some()
            }
            _ => {
                set_branch_scroll(&mut state.shell, 0);
                let popped = state.shell.branch_filter.pop().is_some();
                sync_selection_to_filter(state);
                popped
            }
        },
        VK_UP => {
            move_selection(state, -1);
            true
        }
        VK_DOWN => {
            move_selection(state, 1);
            true
        }
        VK_PRIOR => {
            let next = state.shell.w6.branch_scroll_offset.saturating_sub(10);
            set_branch_scroll(&mut state.shell, next);
            clamp_selected_after_page(state, -10);
            true
        }
        VK_NEXT => {
            let next = state.shell.w6.branch_scroll_offset.saturating_add(10);
            set_branch_scroll(&mut state.shell, next);
            clamp_selected_after_page(state, 10);
            true
        }
        VK_RETURN if state.shell.new_branch_open => {
            let _ = reduce_git_commit_message(state, WorkbenchMsg::ConfirmNewBranch);
            true
        }
        VK_RETURN => {
            activate_selected_row(state);
            true
        }
        _ => false,
    }
}

/// Handles layered Escape dismissal: prompt -> inline form -> new branch -> filter -> popup.
fn handle_escape_key(state: &mut WorkbenchState) -> bool {
    if state.shell.branch_flow.prompt.is_some() {
        let _ = reduce_git_commit_message(state, WorkbenchMsg::CancelNewBranch);
    } else if state.shell.new_branch_open {
        state.shell.new_branch_open = false;
        state.shell.new_branch_error = None;
        state.shell.active_input = ActiveInput::BranchFilter;
    } else if !state.shell.branch_filter.is_empty() {
        state.shell.branch_filter.clear();
        state.shell.branch_flow.selected_row = None;
        set_branch_scroll(&mut state.shell, 0);
    } else {
        state.shell.w6.branch_alt_held = false;
        state.shell.branch_flow.reset_popup_nav();
        set_branch_scroll(&mut state.shell, 0);
        state.shell.close_popup();
    }
    true
}

/// Handles keys while an inline `CheckoutTag`, `NewWorktree`, or `RenameBranch` form is open.
fn handle_inline_form_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_ESCAPE => {
            w22_actions::cancel_inline_form(state);
            true
        }
        VK_RETURN => {
            if let Err(err) = w22_actions::submit_inline_form(state) {
                state.shell.notice = Some(err);
            }
            true
        }
        VK_TAB => {
            if let Some(BranchInlineForm::NewWorktree { focus_path, .. }) =
                state.shell.branch_flow.inline_form.as_mut()
            {
                *focus_path = !*focus_path;
            }
            true
        }
        VK_BACK => {
            let mut sync_path = false;
            match state.shell.branch_flow.inline_form.as_mut() {
                Some(BranchInlineForm::CheckoutTag { input, error }) => {
                    *error = None;
                    let _ = input.pop();
                }
                Some(BranchInlineForm::NewWorktree {
                    branch,
                    path,
                    focus_path,
                    path_edited,
                    error,
                    ..
                }) => {
                    *error = None;
                    if *focus_path {
                        *path_edited = true;
                        let _ = path.pop();
                    } else {
                        let _ = branch.pop();
                        sync_path = true;
                    }
                }
                Some(BranchInlineForm::RenameBranch {
                    new_name, error, ..
                }) => {
                    *error = None;
                    let _ = new_name.pop();
                }
                None => {}
            }
            if sync_path {
                w22_actions::sync_worktree_suggested_path(state);
            }
            true
        }
        _ => false,
    }
}

/// Routes single-line text input into inline forms, the new-branch field, or the popup filter.
pub(super) fn handle_branch_popup_text(state: &mut WorkbenchState, text: &str) -> bool {
    if state.shell.open_popup != Some(PopupKind::Branch) {
        return false;
    }
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    if state.shell.branch_flow.inline_form.is_some() {
        let mut sync_path = false;
        match state.shell.branch_flow.inline_form.as_mut() {
            Some(BranchInlineForm::CheckoutTag { input, error }) => {
                *error = None;
                input.push_str(&filtered);
            }
            Some(BranchInlineForm::NewWorktree {
                branch,
                path,
                focus_path,
                path_edited,
                error,
                ..
            }) => {
                *error = None;
                if *focus_path {
                    *path_edited = true;
                    path.push_str(&filtered);
                } else {
                    branch.push_str(&filtered);
                    sync_path = true;
                }
            }
            Some(BranchInlineForm::RenameBranch {
                new_name, error, ..
            }) => {
                *error = None;
                new_name.push_str(&filtered);
            }
            None => {}
        }
        if sync_path {
            w22_actions::sync_worktree_suggested_path(state);
        }
        return true;
    }
    match state.shell.active_input {
        ActiveInput::NewBranch => {
            state.shell.new_branch_error = None;
            state.shell.new_branch_name.push_str(&filtered);
        }
        _ => {
            state.shell.active_input = ActiveInput::BranchFilter;
            set_branch_scroll(&mut state.shell, 0);
            state.shell.branch_filter.push_str(&filtered);
            sync_selection_to_filter(state);
        }
    }
    true
}

/// Computes the current visible navigable rows matching the emitted Branch popup.
fn current_nav_targets(state: &WorkbenchState) -> Vec<NavTarget> {
    let Ok(controller) = state.controller.try_borrow() else {
        return Vec::new();
    };
    collect_nav_targets(
        &state.shell,
        controller.branch_inventory(),
        controller.active_branch_label(),
    )
}

/// Moves the highlighted keyboard selection cursor by `delta` and keeps scroll aligned.
fn move_selection(state: &mut WorkbenchState, delta: isize) {
    let targets = current_nav_targets(state);
    if targets.is_empty() {
        let next = if delta < 0 {
            state
                .shell
                .w6
                .branch_scroll_offset
                .saturating_sub(delta.unsigned_abs())
        } else {
            state.shell.w6.branch_scroll_offset.saturating_add(delta as usize)
        };
        set_branch_scroll(&mut state.shell, next);
        state.shell.branch_flow.selected_row = None;
        return;
    }
    let last = targets.len() - 1;
    let next = match state.shell.branch_flow.selected_row {
        None if delta > 0 => 0,
        None => last,
        Some(cur) if delta < 0 => cur.saturating_sub(delta.unsigned_abs()),
        Some(cur) => cur.saturating_add(delta as usize).min(last),
    };
    state.shell.branch_flow.selected_row = Some(next);
    let branch_pos = targets[..=next]
        .iter()
        .filter(|t| matches!(t, NavTarget::BranchEntry { .. }))
        .count()
        .saturating_sub(1);
    if matches!(targets.get(next), Some(NavTarget::BranchEntry { .. })) {
        set_branch_scroll(&mut state.shell, branch_pos);
    } else if next == 0 {
        set_branch_scroll(&mut state.shell, 0);
    }
}

/// Moves the highlighted cursor alongside `PageUp`/`PageDown` without restricting scroll offset.
fn clamp_selected_after_page(state: &mut WorkbenchState, delta: isize) {
    let targets = current_nav_targets(state);
    if targets.is_empty() {
        state.shell.branch_flow.selected_row = None;
        return;
    }
    let last = targets.len() - 1;
    let cur = state.shell.branch_flow.selected_row.unwrap_or(0);
    let next = if delta < 0 {
        cur.saturating_sub(delta.unsigned_abs())
    } else {
        cur.saturating_add(delta as usize).min(last)
    };
    state.shell.branch_flow.selected_row = Some(next);
}

/// Auto-highlights the first matching target while a filter query is active so Enter acts immediately.
fn sync_selection_to_filter(state: &mut WorkbenchState) {
    if state.shell.branch_filter.trim().is_empty() {
        state.shell.branch_flow.selected_row = None;
        return;
    }
    let targets = current_nav_targets(state);
    state.shell.branch_flow.selected_row = (!targets.is_empty()).then_some(0);
}

/// Executes the currently highlighted row when `Enter` is pressed with no inline form open.
fn activate_selected_row(state: &mut WorkbenchState) {
    let targets = current_nav_targets(state);
    let idx = match state.shell.branch_flow.selected_row {
        Some(idx) => idx,
        None if !state.shell.branch_filter.trim().is_empty() && !targets.is_empty() => 0,
        None => return,
    };
    let Some(target) = targets.get(idx).cloned() else {
        return;
    };
    let res = match target {
        NavTarget::QuickAction(action) => activate_quick_action(state, action),
        NavTarget::MultiRepo(repo_index) => {
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.switch_active_git_repo(repo_index);
            }
            state.shell.branch_flow.selected_row = None;
            Ok(())
        }
        NavTarget::MultiRepoBranch { repo_index, branch } => {
            let is_active = state.shell.w6.git_multi.active_index == Some(repo_index);
            if is_active {
                let full_ref = format!("refs/heads/{branch}");
                let ref_id = state.paths.borrow_mut().intern(&full_ref);
                reduce_git_commit_message(state, WorkbenchMsg::CheckoutBranch(ref_id))
            } else {
                if let Ok(mut controller) = state.controller.try_borrow_mut() {
                    controller.switch_active_git_repo(repo_index);
                }
                Ok(())
            }
        }
        NavTarget::BranchEntry { full_ref, is_local } => {
            let can_checkout = state.controller.try_borrow().ok().is_some_and(|c| {
                let list = c.branch_inventory();
                let pool = if is_local { list.local() } else { list.remote() };
                pool.iter()
                    .find(|entry| entry.full_ref() == full_ref)
                    .is_some_and(|entry| !entry.is_current() && !entry.occupied_by_other_worktree())
            });
            if can_checkout {
                let ref_id = state.paths.borrow_mut().intern(&full_ref);
                state.shell.w6.branch_menu_ref = None;
                state.shell.branch_flow.reset_popup_nav();
                state.shell.close_popup();
                reduce_git_commit_message(state, WorkbenchMsg::CheckoutBranch(ref_id))
            } else {
                state.shell.w6.branch_menu_ref = Some(full_ref);
                Ok(())
            }
        }
        NavTarget::CreateFallback(query) => {
            state.shell.new_branch_name = query;
            state.shell.new_branch_open = true;
            state.shell.new_branch_error = None;
            state.shell.active_input = ActiveInput::NewBranch;
            Ok(())
        }
    };
    if let Err(err) = res {
        state.shell.notice = Some(err);
    }
}

/// Dispatches the selected top-section quick action row.
fn activate_quick_action(state: &mut WorkbenchState, action: QuickActionId) -> Result<(), String> {
    match action {
        QuickActionId::UpdateProject => w22_actions::trigger_update_project(state),
        QuickActionId::Commit => {
            state.shell.close_popup();
            state
                .shell
                .activate_panel(crate::workbench_app::shell_state::PanelId::Commit);
            state.shell.active_input = ActiveInput::Commit;
            Ok(())
        }
        QuickActionId::Push => reduce_git_commit_message(state, WorkbenchMsg::PushCurrentBranch),
        QuickActionId::NewBranch => {
            reduce_git_commit_message(state, WorkbenchMsg::ToggleNewBranchInput)
        }
        QuickActionId::NewWorktree => {
            w22_actions::open_new_worktree_form(state);
            Ok(())
        }
        QuickActionId::CheckoutTag => {
            let query = state.shell.branch_filter.trim().to_owned();
            if query.is_empty() {
                w22_actions::open_checkout_tag_form(state);
                Ok(())
            } else {
                let root = state.controller.try_borrow().map_err(|_| "controller busy".to_owned())?.active_branch_repo_root();
                w22_actions::execute_checkout_ref(&root, &query)?;
                if let Ok(mut c) = state.controller.try_borrow_mut() {
                    c.sync_branch_label_from_head();
                    c.request_git_async_refresh();
                    c.git_log_mut().spawn_log_reload_async();
                }
                state.shell.branch_flow.reset_popup_nav();
                state.shell.branch_filter.clear();
                state.shell.close_popup();
                Ok(())
            }
        }
    }
}

/// Synchronizes keyboard scroll offset with the emitted popup scroll position.
fn set_branch_scroll(shell: &mut crate::workbench_app::shell_state::ShellState, next: usize) {
    shell.w6.branch_scroll_offset = next;
    shell.w6.branch_popup_scroll = next;
}

/// Dispatches `Ctrl+T` (update project) and `Ctrl+Shift+K` (push); `Ctrl+K` is owned by keymap.
pub(super) fn handle_git_shortcut(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact_mods: u16,
    mod_control: u16,
    mod_shift: u16,
) -> bool {
    const VK_K: u32 = 0x4B;
    const VK_T: u32 = 0x54;
    if exact_mods == mod_control && virtual_key == VK_T {
        state.shell.suppress_ctrl_char = Some('t');
        if let Err(error) = reduce_git_commit_message(state, WorkbenchMsg::UpdateProject) {
            state.shell.notice = Some(error);
        }
        return true;
    }
    if exact_mods == (mod_control | mod_shift) && virtual_key == VK_K {
        state.shell.suppress_ctrl_char = Some('k');
        if let Err(error) = reduce_git_commit_message(state, WorkbenchMsg::PushCurrentBranch) {
            state.shell.notice = Some(error);
        }
        return true;
    }
    false
}
