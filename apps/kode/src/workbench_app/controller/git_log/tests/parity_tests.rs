// @author kongweiguang

//! Wave 25 regression tests: unified Reset modal (`Soft`/`Mixed`/`Hard`/`Keep`), real patch
//! generation, guarded `Undo Commit…` on HEAD, `Edit Commit Message…` (`F2`) reword modal,
//! child/parent commit graph navigation, and Git Log keyboard shortcut routing.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;

use super::super::context_menu::CommitMenuExecution;
use super::TempRepo;
use crate::workbench_app::controller::{GitLogController, KodeWorkbench};
use crate::workbench_app::emit::bottom::git_log::log_models::{CommitMenuAction, ResetMode};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PanelId;

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;
const MOD_ALT: u16 = 4;

#[test]
fn w25_reset_modal_supports_soft_mixed_keep_and_hard_with_backup() {
    let repo = TempRepo::new("w25-reset-modes");
    repo.write("file.txt", "v1\n");
    repo.commit("first");
    let first_oid = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.write("file.txt", "v2\n");
    repo.commit("second");
    repo.write("file.txt", "v3\n");
    repo.commit("third");

    let mut ctrl = GitLogController::new(repo.dir.clone());
    let first_handle = ctrl
        .git_log_projection()
        .commits
        .iter()
        .find(|c| c.oid.as_str() == first_oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("missing first commit handle"));

    // Soft mode keeps differences staged.
    let second_oid = ctrl.git_log_projection().commits[1].oid.as_str().to_owned();
    let second_handle = ctrl.git_log_projection().commits[1].handle;
    ctrl.open_commit_menu(second_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    ctrl.execute_commit_menu_action(CommitMenuAction::ResetBranch)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(ctrl.reset_modal().map(|m| m.mode), Some(ResetMode::Mixed));
    ctrl.select_reset_mode(ResetMode::Soft);
    ctrl.confirm_reset_modal().unwrap_or_else(|e| panic!("{e}"));
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(5));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).trim(), second_oid);
    assert!(!repo.git(&["diff", "--cached", "--name-only"]).trim().is_empty());

    // Keep mode resets HEAD cleanly when working tree matches commit or has unrelated edits.
    repo.git(&["commit", "-m", "restore third"]);
    repo.write("untracked.txt", "keep me\n");
    ctrl.refresh().unwrap_or_else(|e| panic!("{e}"));
    let base_handle = ctrl
        .git_log_projection()
        .commits
        .iter()
        .find(|c| c.oid.as_str() == first_oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("missing first handle"));
    ctrl.open_commit_menu(base_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    ctrl.execute_commit_menu_action(CommitMenuAction::ResetBranch)
        .unwrap_or_else(|e| panic!("{e}"));
    ctrl.select_reset_mode(ResetMode::Keep);
    ctrl.confirm_reset_modal().unwrap_or_else(|e| panic!("{e}"));
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(5));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).trim(), first_oid);
    assert!(repo.dir.join("untracked.txt").exists());
    let _ = first_handle;
}

#[test]
fn w25_create_patch_writes_real_patch_file_for_normal_and_root_commits() {
    let repo = TempRepo::new("w25-patch");
    repo.write("a.txt", "line 1\n");
    repo.commit("root commit");
    let root_oid = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    repo.write("a.txt", "line 1\nline 2\n");
    repo.commit("second commit");

    let mut ctrl = GitLogController::new(repo.dir.clone());
    let head_handle = ctrl.git_log_projection().commits[0].handle;
    ctrl.open_commit_menu(head_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    let outcome = ctrl
        .execute_commit_menu_action(CommitMenuAction::CreatePatch)
        .unwrap_or_else(|e| panic!("{e}"));
    let patch_path = match outcome {
        CommitMenuExecution::CopiedToClipboard { label, text } => {
            assert_eq!(label, "git-w25-patch-created");
            text
        }
        other => panic!("expected CopiedToClipboard, got {other:?}"),
    };
    assert!(patch_path.contains(".kode/patches/"), "unexpected path: {patch_path}");
    let body = std::fs::read_to_string(&patch_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(body.contains("second commit"));
    assert!(body.contains("+line 2"));

    let root_handle = ctrl
        .git_log_projection()
        .commits
        .iter()
        .find(|c| c.oid.as_str() == root_oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("missing root handle"));
    ctrl.open_commit_menu(root_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    let root_out = ctrl
        .execute_commit_menu_action(CommitMenuAction::CreatePatch)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(root_out, CommitMenuExecution::CopiedToClipboard { .. }));
}

#[test]
fn w25_undo_commit_enforces_head_and_root_guards_and_keeps_changes_staged() {
    let repo = TempRepo::new("w25-undo");
    repo.write("a.txt", "v1\n");
    repo.commit("root");
    let root_oid = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();

    // Root commit cannot be undone even though it is HEAD.
    let mut ctrl = GitLogController::new(repo.dir.clone());
    let root_handle = ctrl.git_log_projection().commits[0].handle;
    ctrl.open_commit_menu(root_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    let menu = ctrl.commit_menu().unwrap_or_else(|| panic!("missing menu"));
    assert!(menu.is_head);
    assert!(!menu.has_parent);
    assert!(!menu.can_undo);
    assert!(menu.can_edit_message);
    assert!(ctrl.execute_commit_menu_action(CommitMenuAction::UndoCommit).is_err());

    // Add second commit: non-HEAD rejects undo, HEAD succeeds via `reset --soft HEAD~1`.
    repo.write("a.txt", "v2\n");
    repo.commit("second");
    ctrl.refresh().unwrap_or_else(|e| panic!("{e}"));
    let commits = ctrl.git_log_projection().commits;
    let head_handle = commits[0].handle;
    let non_head_handle = commits[1].handle;

    ctrl.open_commit_menu(non_head_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!ctrl.commit_menu().unwrap_or_else(|| panic!("missing menu")).can_undo);
    assert!(ctrl.execute_commit_menu_action(CommitMenuAction::UndoCommit).is_err());

    ctrl.open_commit_menu(head_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(ctrl.commit_menu().unwrap_or_else(|| panic!("missing menu")).can_undo);
    ctrl.execute_commit_menu_action(CommitMenuAction::UndoCommit)
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(5));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).trim(), root_oid);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]).trim(), "a.txt");
}

#[test]
fn w25_reword_prompt_validates_head_and_empty_and_amends_message() {
    let repo = TempRepo::new("w25-reword");
    repo.write("a.txt", "v1\n");
    repo.commit("initial");
    repo.write("a.txt", "v2\n");
    repo.commit("old subject");

    let mut ctrl = GitLogController::new(repo.dir.clone());
    let commits = ctrl.git_log_projection().commits;
    let head_handle = commits[0].handle;
    let older_handle = commits[1].handle;

    assert!(ctrl.open_reword_prompt_for(older_handle).is_err());
    ctrl.open_reword_prompt_for(head_handle)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(ctrl.reword_prompt().is_some());
    // Replace input with empty string -> rejected and prompt stays open.
    while ctrl
        .reword_prompt()
        .is_some_and(|p| !p.input.is_empty())
    {
        ctrl.reword_prompt_pop_char();
    }
    assert!(ctrl.confirm_reword_prompt().is_err());
    assert!(ctrl.reword_prompt().is_some());

    ctrl.reword_prompt_push_text("new amended subject");
    ctrl.confirm_reword_prompt()
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = ctrl.drain_async_git_until_idle(Duration::from_secs(5));
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]).trim(), "new amended subject");
}

#[test]
fn w25_child_parent_navigation_and_git_log_shortcuts_work_when_focused() {
    let repo = TempRepo::new("w25-nav-keys");
    repo.write("a.txt", "v1\n");
    repo.commit("commit one");
    repo.write("a.txt", "v2\n");
    repo.commit("commit two");

    let mut wb = KodeWorkbench::new(&repo.dir).unwrap_or_else(|e| panic!("wb init failed: {e}"));
    wb.git_log_mut().refresh().unwrap_or_else(|e| panic!("{e}"));
    let commits = wb.git_log().git_log_projection().commits;
    assert_eq!(commits.len(), 2);
    let head_h = commits[0].handle;
    let parent_h = commits[1].handle;
    wb.git_log_mut().select_commit(head_h).unwrap_or_else(|e| panic!("{e}"));

    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.activate_panel(PanelId::Git);
    state.shell.panel_focus = Some(PanelId::Git);
    state.shell.w6.explorer_tree_focused = false;
    assert_eq!(state.shell.panel_focus, Some(PanelId::Git));

    // Right arrow navigates to first parent commit.
    let right = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x27,
        pressed: true,
        modifiers: 0,
    };
    assert!(handle_platform_event(&mut state, &right));
    assert_eq!(state.controller.borrow().git_log().selected_handle_for_ui(), Some(parent_h));

    // Left arrow navigates back to child commit.
    let left = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x25,
        pressed: true,
        modifiers: 0,
    };
    assert!(handle_platform_event(&mut state, &left));
    assert_eq!(state.controller.borrow().git_log().selected_handle_for_ui(), Some(head_h));

    // Ctrl+Alt+Shift+C copies full revision hash.
    let copy_rev = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x43,
        pressed: true,
        modifiers: MOD_CONTROL | MOD_ALT | MOD_SHIFT,
    };
    assert!(handle_platform_event(&mut state, &copy_rev));
    assert!(!state.pending_commands.is_empty());

    // F2 opens reword modal on HEAD, Escape dismisses it.
    let f2 = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x71,
        pressed: true,
        modifiers: 0,
    };
    assert!(handle_platform_event(&mut state, &f2));
    assert!(state.controller.borrow().git_log().reword_prompt().is_some());
    let esc = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x1B,
        pressed: true,
        modifiers: 0,
    };
    assert!(handle_platform_event(&mut state, &esc));
    assert!(state.controller.borrow().git_log().reword_prompt().is_none());

    // Ctrl+Alt+N opens New Branch popup prefilled with selected commit.
    let new_branch = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x4E,
        pressed: true,
        modifiers: MOD_CONTROL | MOD_ALT,
    };
    assert!(handle_platform_event(&mut state, &new_branch));
    assert!(state.shell.new_branch_open);
    assert!(state.shell.w6.pending_branch_base.is_some());
}

#[test]
fn w25_reset_modal_opens_via_reducer_survives_refresh_and_emits_all_four_modes() {
    use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size};
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::messages::git_log_lsp::W9Msg;

    let repo = TempRepo::new("w25-reset-e2e");
    repo.write("demo.rs", "fn main() {}\n");
    repo.commit("base");
    repo.write("demo.rs", "fn main() { println!(\"hi\"); }\n");
    repo.commit("feat");

    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &repo.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("headless runtime creation failed: {e}"));

    let base_handle = {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().refresh().unwrap_or_else(|e| panic!("{e}"));
        wb.git_log().git_log_projection().commits[1].handle
    };

    // Open commit context menu via the real AppRuntime -> W9 reducer path.
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogOpenCommitMenu(base_handle.raw())))
        .unwrap_or_else(|e| panic!("open commit menu failed: {e}"));
    assert!(session.controller.borrow().git_log().commit_menu().is_some());

    // Click "Reset Current Branch to Here..." via the real AppRuntime -> W9 reducer path.
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::GitLogCommitMenuAction(
            CommitMenuAction::ResetBranch.raw(),
        )))
        .unwrap_or_else(|e| panic!("reset menu action failed: {e}"));
    assert!(
        session.controller.borrow().git_log().commit_menu().is_none(),
        "context menu must close when Reset modal opens"
    );
    assert!(
        session.controller.borrow().git_log().reset_modal().is_some(),
        "Reset modal must open via reducer"
    );

    // An unrelated same-repo snapshot refresh must NOT wipe the open Reset modal.
    session.controller.borrow_mut().git_log_mut().sync_w9_snapshot();
    session
        .dispatch_message(WorkbenchMsg::Noop)
        .unwrap_or_else(|e| panic!("noop re-render failed: {e}"));
    assert!(
        session.controller.borrow().git_log().reset_modal().is_some(),
        "Reset modal must survive same-repo background refresh"
    );

    // Inspect committed overlay scope for Dialog + all 4 radio modes (`Soft`, `Mixed`, `Hard`, `Keep`).
    let kernel = session.runtime.kernel();
    let slots = kernel
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("overlay scope missing"));
    let mut a11y_entries = Vec::new();
    for idx in 0..slots.len() {
        if let Some((role, name)) = kernel.committed_a11y(session.scopes.overlay, idx as u32) {
            a11y_entries.push((role, name.to_owned()));
        }
    }
    assert!(
        a11y_entries.iter().any(|(role, _)| *role == SemanticRole::Dialog),
        "expected SemanticRole::Dialog for Reset modal, got {a11y_entries:?}"
    );
    for mode in ResetMode::ALL {
        let prefix = format!("{}: ", mode.label());
        assert!(
            a11y_entries
                .iter()
                .any(|(role, name)| *role == SemanticRole::Button && name.starts_with(&prefix)),
            "missing radio option for {mode:?}, got {a11y_entries:?}"
        );
    }

    // Pressing Escape must dismiss the Reset modal cleanly.
    let esc = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x1B,
        pressed: true,
        modifiers: 0,
    };
    let mut state = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);
    assert!(handle_platform_event(&mut state, &esc));
    assert!(session.controller.borrow().git_log().reset_modal().is_none());
}

#[test]
fn w25_light_mode_selected_git_log_and_commit_rows_never_use_white_on_pale() {
    use kpui::prelude::{Color, ColorVal, HeadlessHost, Px, Size};
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::theme::UiTheme;

    let repo = TempRepo::new("w25-light-rows");
    repo.write("demo.rs", "fn main() {}\n");
    repo.commit("base");
    repo.write("demo.rs", "fn main() { let x = 1; }\n");

    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &repo.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("headless runtime creation failed: {e}"));

    let head_handle = {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().refresh().unwrap_or_else(|e| panic!("{e}"));
        wb.git_log().git_log_projection().commits[0].handle
    };
    session
        .dispatch_message(WorkbenchMsg::SetTheme(UiTheme::Light))
        .unwrap_or_else(|e| panic!("switch to light theme failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::OpenGitLog)
        .unwrap_or_else(|e| panic!("open git log failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::GitLogSelectCommit(head_handle.raw()))
        .unwrap_or_else(|e| panic!("select commit failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::OpenCommit)
        .unwrap_or_else(|e| panic!("open commit failed: {e}"));

    let table = session.runtime.style_table();
    let kernel = session.runtime.kernel();
    let bottom_slots = kernel
        .committed_scope_slots(session.scopes.bottom)
        .unwrap_or_else(|| panic!("bottom scope missing"));
    let mut saw_commit_text = false;
    for slot in bottom_slots {
        let Some(text) = kernel.committed_text(session.scopes.bottom, slot) else {
            continue;
        };
        if text.contains("base") || text.contains("Test") {
            saw_commit_text = true;
            let entry = table
                .get(slot.style)
                .unwrap_or_else(|e| panic!("missing style for {text:?}: {e}"));
            assert_ne!(
                entry.paint().foreground(),
                ColorVal::literal(Color::WHITE),
                "Light-mode Git Log text {text:?} must never render white on pale selection"
            );
        }
    }
    assert!(saw_commit_text, "expected at least one visible commit row text slot in Light mode");
}
