// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 branch submenu actions, inline forms, and multi-repo-safe Git execution helpers.

use std::path::Path;

use kode_core::i18n::ArgValue;
use kode_git::commit_flow::validate_branch_name;
use kode_git::{GitCliRepo, default_worktree_sibling_path, list_branches};

use super::flow::{reduce_push_current, reduce_update_project};
use super::ui::BranchInlineForm;
pub(crate) use super::w22_exec::{
    build_branch_compare_doc, execute_add_worktree, execute_branch_push, execute_checkout_ref,
    execute_rename_branch,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// High-bit tag namespace multiplexed onto `extra_w9.branch_toggle_menu` (`Route<u64>`).
///
/// `PathInterner` allocates sequential 1-based IDs starting at 1, so keeping tags in bits
/// 56..64 avoids collisions while keeping all Wave 22 branch actions inside owned files.
const TAG_MASK: u64 = 0xFF << 56;
pub(crate) const ACTION_NEW_FROM_HERE: u64 = 0x01 << 56;
pub(crate) const ACTION_COMPARE_CURRENT: u64 = 0x02 << 56;
pub(crate) const ACTION_RENAME_OPEN: u64 = 0x03 << 56;
pub(crate) const ACTION_PUSH_BRANCH: u64 = 0x04 << 56;
pub(crate) const ACTION_SUBMIT_INLINE_FORM: u64 = 0x05 << 56;
pub(crate) const ACTION_CANCEL_INLINE_FORM: u64 = 0x06 << 56;
pub(crate) const ACTION_WT_FOCUS_BRANCH: u64 = 0x07 << 56;
pub(crate) const ACTION_WT_FOCUS_PATH: u64 = 0x08 << 56;
pub(crate) const ACTION_WT_TOGGLE_CREATE: u64 = 0x09 << 56;
pub(crate) const ACTION_QUICK_FETCH: u64 = 0x0A << 56;

/// Packs a Wave 22 action tag with an interned reference ID payload.
#[must_use]
pub(crate) const fn encode_branch_action(tag: u64, payload: u64) -> u64 {
    (tag & TAG_MASK) | (payload & !TAG_MASK)
}

/// Splits a raw `branch_toggle_menu` route payload into `(tag, ref_id)`.
#[must_use]
pub(crate) const fn decode_branch_action(raw: u64) -> (u64, u64) {
    (raw & TAG_MASK, raw & !TAG_MASK)
}

/// Strips `refs/heads/` or `refs/remotes/` to produce a short Git ref name.
#[must_use]
pub(crate) fn short_branch_ref(full_ref: &str) -> &str {
    full_ref
        .strip_prefix("refs/heads/")
        .or_else(|| full_ref.strip_prefix("refs/remotes/"))
        .unwrap_or(full_ref)
}

/// Looks up an interned ref string from `state.paths`.
fn lookup_ref(state: &WorkbenchState, ref_id: u64) -> Option<String> {
    state
        .paths
        .try_borrow()
        .ok()
        .and_then(|paths| paths.get(ref_id).map(str::to_owned))
        .filter(|value| !value.trim().is_empty())
}

/// Resolves the active sub-repo root without touching `workspace_root_str()` when a sub-repo exists.
fn active_repo_root(state: &WorkbenchState) -> Result<std::path::PathBuf, String> {
    let controller = state
        .controller
        .try_borrow()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    Ok(controller.active_branch_repo_root())
}

/// Requests async Git status and log refreshes after a branch/worktree mutation.
fn refresh_active_repo_views(state: &mut WorkbenchState) {
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.request_git_async_refresh();
        controller.git_log_mut().spawn_log_reload_async();
    }
}

/// Dispatches tagged Wave 22 actions sent through `extra_w9.branch_toggle_menu`.
///
/// Returns `Ok(true)` when a tagged action was handled, or `Ok(false)` when `raw` is a
/// plain interned ref ID that should toggle the branch submenu.
pub(crate) fn dispatch_tagged_branch_action(
    state: &mut WorkbenchState,
    raw: u64,
) -> Result<bool, String> {
    let (tag, payload) = decode_branch_action(raw);
    if tag == 0 {
        return Ok(false);
    }
    match tag {
        ACTION_NEW_FROM_HERE => {
            if let Some(full_ref) = lookup_ref(state, payload) {
                open_new_branch_from_here(state, &full_ref);
            }
        }
        ACTION_COMPARE_CURRENT => {
            if let Some(full_ref) = lookup_ref(state, payload) {
                compare_branch_with_current(state, &full_ref)?;
            }
        }
        ACTION_RENAME_OPEN => {
            if let Some(full_ref) = lookup_ref(state, payload) {
                open_rename_branch_form(state, &full_ref);
            }
        }
        ACTION_PUSH_BRANCH => {
            if let Some(full_ref) = lookup_ref(state, payload) {
                push_branch_target(state, &full_ref)?;
            }
        }
        ACTION_SUBMIT_INLINE_FORM => submit_inline_form(state)?,
        ACTION_CANCEL_INLINE_FORM => cancel_inline_form(state),
        ACTION_WT_FOCUS_BRANCH => set_worktree_focus(state, false),
        ACTION_WT_FOCUS_PATH => set_worktree_focus(state, true),
        ACTION_WT_TOGGLE_CREATE => toggle_worktree_create_branch(state),
        ACTION_QUICK_FETCH => super::flow::reduce_fetch_active_repo(state)?,
        other => return super::w23_safety::dispatch_w23_action(state, other, payload),
    }
    Ok(true)
}

/// Opens the inline New Branch form seeded with `full_ref` as its start point.
pub(crate) fn open_new_branch_from_here(state: &mut WorkbenchState, full_ref: &str) {
    let short = short_branch_ref(full_ref).to_owned();
    state.shell.branch_flow.inline_form = None;
    state.shell.branch_flow.selected_row = None;
    state.shell.w6.branch_menu_ref = None;
    state.shell.w6.pending_branch_base = Some((full_ref.to_owned(), short));
    state.shell.new_branch_open = true;
    state.shell.new_branch_name.clear();
    state.shell.new_branch_checkout = true;
    state.shell.new_branch_error = None;
    state.shell.active_input = ActiveInput::NewBranch;
}

/// Opens the inline Rename Branch form for a local branch inside the Branch popup.
pub(crate) fn open_rename_branch_form(state: &mut WorkbenchState, full_ref: &str) {
    let old_name = short_branch_ref(full_ref).to_owned();
    state.shell.new_branch_open = false;
    state.shell.new_branch_error = None;
    state.shell.w6.branch_menu_ref = None;
    state.shell.branch_flow.selected_row = None;
    state.shell.branch_flow.inline_form = Some(BranchInlineForm::RenameBranch {
        full_ref: full_ref.to_owned(),
        new_name: old_name.clone(),
        old_name,
        error: None,
    });
}

/// Opens the inline `Checkout Tag or Revision…` form inside the Branch popup.
pub(crate) fn open_checkout_tag_form(state: &mut WorkbenchState) {
    state.shell.new_branch_open = false;
    state.shell.new_branch_error = None;
    state.shell.w6.branch_menu_ref = None;
    state.shell.branch_flow.selected_row = None;
    state.shell.branch_flow.inline_form = Some(BranchInlineForm::CheckoutTag {
        input: String::new(),
        error: None,
    });
}

/// Opens the inline `New Worktree…` form targeting the active sub-repository.
pub(crate) fn open_new_worktree_form(state: &mut WorkbenchState) {
    let default_path = active_repo_root(state)
        .ok()
        .map(|root| default_worktree_sibling_path(&root, "wt").display().to_string())
        .unwrap_or_default();
    state.shell.new_branch_open = false;
    state.shell.new_branch_error = None;
    state.shell.w6.branch_menu_ref = None;
    state.shell.branch_flow.selected_row = None;
    state.shell.branch_flow.inline_form = Some(BranchInlineForm::NewWorktree {
        branch: String::new(),
        path: default_path,
        focus_path: false,
        path_edited: false,
        create_branch: true,
        error: None,
    });
}

/// Cancels any active Wave 22 inline form and returns focus to the branch filter.
pub(crate) fn cancel_inline_form(state: &mut WorkbenchState) {
    state.shell.branch_flow.inline_form = None;
    state.shell.active_input = ActiveInput::BranchFilter;
}

/// Switches focus between the Branch and Path inputs inside the inline New Worktree form.
pub(crate) fn set_worktree_focus(state: &mut WorkbenchState, focus_path: bool) {
    if let Some(BranchInlineForm::NewWorktree {
        focus_path: current,
        ..
    }) = state.shell.branch_flow.inline_form.as_mut()
    {
        *current = focus_path;
    }
}

/// Toggles whether `New Worktree…` passes `-b` to create a new branch.
pub(crate) fn toggle_worktree_create_branch(state: &mut WorkbenchState) {
    if let Some(BranchInlineForm::NewWorktree { create_branch, .. }) =
        state.shell.branch_flow.inline_form.as_mut()
    {
        *create_branch = !*create_branch;
    }
}

/// Updates the auto-suggested sibling worktree path when editing the branch field.
pub(crate) fn sync_worktree_suggested_path(state: &mut WorkbenchState) {
    let root = active_repo_root(state).ok();
    let Some(BranchInlineForm::NewWorktree {
        branch,
        path,
        path_edited,
        ..
    }) = state.shell.branch_flow.inline_form.as_mut()
    else {
        return;
    };
    if *path_edited {
        return;
    }
    let Some(repo_root) = root else {
        return;
    };
    let name = if branch.trim().is_empty() {
        "wt"
    } else {
        branch.trim()
    };
    *path = default_worktree_sibling_path(&repo_root, name)
        .display()
        .to_string();
}

/// Submits the active Wave 22 inline form against the active sub-repository.
pub(crate) fn submit_inline_form(state: &mut WorkbenchState) -> Result<(), String> {
    let Some(form) = state.shell.branch_flow.inline_form.clone() else {
        return Ok(());
    };
    let root = active_repo_root(state)?;
    match form {
        BranchInlineForm::CheckoutTag { input, .. } => submit_checkout_tag(state, &root, &input),
        BranchInlineForm::NewWorktree {
            branch,
            path,
            create_branch,
            ..
        } => submit_new_worktree(state, &root, &branch, &path, create_branch),
        BranchInlineForm::RenameBranch {
            old_name, new_name, ..
        } => submit_rename_branch(state, &root, &old_name, &new_name),
    }
    Ok(())
}

/// Records an inline branch mutation in `Git -> Console` attributed to `repo_root` and emits a toast.
fn log_and_toast(
    state: &mut WorkbenchState,
    repo_root: &Path,
    cmd: &str,
    ok: bool,
    output: &str,
    message: &str,
) {
    use crate::workbench_app::services::notifications::ToastSeverity;
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller.git_log_mut().record_git_console_in_repo(
            Some(repo_root),
            cmd,
            std::time::Instant::now(),
            Some(if ok { 0 } else { 1 }),
            output,
        );
    }
    let severity = if ok { ToastSeverity::Success } else { ToastSeverity::Error };
    state.shell.notifications.push_bridged_notice(
        severity,
        message,
        "git-branches",
        crate::workbench_app::messages::feedback::current_epoch_ms(),
    );
}

/// Executes the inline Checkout Tag/Revision form against `root`.
fn submit_checkout_tag(state: &mut WorkbenchState, root: &Path, input: &str) {
    let target = input.trim();
    if target.is_empty() {
        set_inline_error(state, tr("git-w22-ref-empty"));
        return;
    }
    let cmd = format!("git checkout {target}");
    match execute_checkout_ref(root, target) {
        Ok(()) => {
            state.shell.branch_flow.reset_popup_nav();
            state.shell.w6.branch_menu_ref = None;
            state.shell.branch_filter.clear();
            state.shell.close_popup();
            if let Ok(mut controller) = state.controller.try_borrow_mut() {
                controller.sync_branch_label_from_head();
            }
            refresh_active_repo_views(state);
            let msg = tr_args("git-branch-switched", &[("name", ArgValue::Str(target))]);
            log_and_toast(state, root, &cmd, true, "", &msg);
            state.shell.notice = Some(msg);
        }
        Err(err) => {
            log_and_toast(state, root, &cmd, false, &err, &err);
            set_inline_error(state, err);
        }
    }
}

/// Executes the inline New Worktree form against `root`.
fn submit_new_worktree(
    state: &mut WorkbenchState,
    root: &Path,
    branch: &str,
    path: &str,
    create_branch: bool,
) {
    let branch_trimmed = branch.trim();
    let path_trimmed = path.trim();
    if branch_trimmed.is_empty() || path_trimmed.is_empty() {
        set_inline_error(state, tr("git-w22-worktree-required"));
        return;
    }
    if create_branch && let Err(issue) = validate_branch_name(branch_trimmed) {
        set_inline_error(state, issue.detail().to_owned());
        return;
    }
    let cmd = format!("git worktree add {path_trimmed} {branch_trimmed}");
    match execute_add_worktree(root, Path::new(path_trimmed), branch_trimmed, create_branch) {
        Ok(()) => {
            state.shell.branch_flow.reset_popup_nav();
            state.shell.w6.branch_menu_ref = None;
            state.shell.close_popup();
            refresh_active_repo_views(state);
            let msg = tr_args(
                "git-w22-worktree-created",
                &[("branch", ArgValue::Str(branch_trimmed)), ("path", ArgValue::Str(path_trimmed))],
            );
            log_and_toast(state, root, &cmd, true, "", &msg);
            state.shell.notice = Some(msg);
        }
        Err(err) => {
            log_and_toast(state, root, &cmd, false, &err, &err);
            set_inline_error(state, err);
        }
    }
}

/// Executes the inline Rename Branch form against `root`.
fn submit_rename_branch(state: &mut WorkbenchState, root: &Path, old_name: &str, new_name: &str) {
    let target = new_name.trim();
    if let Err(issue) = validate_branch_name(target) {
        set_inline_error(state, issue.detail().to_owned());
        return;
    }
    if target == old_name {
        set_inline_error(state, tr("git-w22-rename-unchanged"));
        return;
    }
    let cmd = format!("git branch -m {old_name} {target}");
    match execute_rename_branch(root, old_name, target) {
        Ok(()) => {
            state.shell.branch_flow.reset_popup_nav();
            state.shell.w6.branch_menu_ref = None;
            refresh_active_repo_views(state);
            let msg = tr_args(
                "git-w22-branch-renamed",
                &[("old", ArgValue::Str(old_name)), ("new", ArgValue::Str(target))],
            );
            log_and_toast(state, root, &cmd, true, "", &msg);
            state.shell.notice = Some(msg);
        }
        Err(err) => {
            log_and_toast(state, root, &cmd, false, &err, &err);
            set_inline_error(state, err);
        }
    }
}

/// Records a validation or Git failure inside the currently open inline form.
fn set_inline_error(state: &mut WorkbenchState, message: String) {
    match state.shell.branch_flow.inline_form.as_mut() {
        Some(
            BranchInlineForm::CheckoutTag { error, .. }
            | BranchInlineForm::NewWorktree { error, .. }
            | BranchInlineForm::RenameBranch { error, .. },
        ) => {
            *error = Some(message);
        }
        None => {}
    }
}

/// Opens a real side-by-side comparison diff between `HEAD` and `full_ref` on the active sub-repo.
pub(crate) fn compare_branch_with_current(
    state: &mut WorkbenchState,
    full_ref: &str,
) -> Result<(), String> {
    let root = active_repo_root(state)?;
    let repo = GitCliRepo::open(&root).map_err(|err| err.to_string())?;
    let current = list_branches(&repo)
        .ok()
        .and_then(|list| list.current_branch().map(str::to_owned))
        .unwrap_or_else(|| "HEAD".to_owned());
    let target = short_branch_ref(full_ref);
    let (doc, diff_lines) = build_branch_compare_doc(&repo, &current, target)?;
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        controller
            .git_log_mut()
            .set_standalone_diff_doc_with_sides(doc, current.clone(), target.to_owned());
        controller.sync_diff_active();
    }
    state.shell.w6.branch_menu_ref = None;
    state.shell.branch_flow.reset_popup_nav();
    state.shell.close_popup();
    state.shell.notice = Some(if diff_lines == 0 {
        tr_args(
            "git-compare-same",
            &[
                ("base", ArgValue::Str(&current)),
                ("target", ArgValue::Str(target)),
            ],
        )
    } else {
        tr_args(
            "git-compare-result",
            &[
                ("base", ArgValue::Str(&current)),
                ("target", ArgValue::Str(target)),
                ("lines", ArgValue::Int(diff_lines as i64)),
            ],
        )
    });
    Ok(())
}

/// Runs push for a branch on the active sub-repo (tracked preview for `HEAD`, async thread otherwise).
pub(crate) fn push_branch_target(
    state: &mut WorkbenchState,
    full_ref: &str,
) -> Result<(), String> {
    let root = active_repo_root(state)?;
    let branch = short_branch_ref(full_ref).to_owned();
    let current = GitCliRepo::open(&root)
        .ok()
        .and_then(|repo| list_branches(&repo).ok())
        .and_then(|list| list.current_branch().map(str::to_owned));
    state.shell.w6.branch_menu_ref = None;
    state.shell.branch_flow.reset_popup_nav();
    if current.as_deref() == Some(branch.as_str()) {
        return reduce_push_current(state);
    }
    let wake = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.wake.clone());
    let branch_label = branch.clone();
    let _ = std::thread::Builder::new()
        .name("kode-git-branch-push".to_owned())
        .spawn(move || {
            let _ = execute_branch_push(&root, &branch);
            if let Some(handle) = wake.as_ref() {
                handle.notify();
            }
        });
    state.shell.close_popup();
    state.shell.notice = Some(tr_args(
        "git-w22-branch-push-bg",
        &[("branch", ArgValue::Str(&branch_label))],
    ));
    Ok(())
}

/// Convenience helper dispatching `UpdateProject` from keyboard navigation.
pub(crate) fn trigger_update_project(state: &mut WorkbenchState) -> Result<(), String> {
    reduce_update_project(state)
}
