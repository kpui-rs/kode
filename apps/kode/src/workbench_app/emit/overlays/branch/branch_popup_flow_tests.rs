// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Branch Popup flow tests covering submenu actions, keyboard navigation,
//! `REGION_OVERLAY` invalidation hashing, Enter checkout, merge/delete rules, and auto-focus.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use kode_core::i18n::LocaleId;
use kode_git::GitCliRepo;
use kpui::prelude::{HeadlessHost, NodeKey, SemanticRole};

use super::super::branch_actions::nav::{NavTarget, QuickActionId, collect_nav_targets};
use super::branch_popup_impact_hash;
use crate::test_support::{TempGitRepo, TempWorkspace, init_git_repo, key_down, make_state, open_session, run_git, text_input};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::branch_ops::ui::BranchInlineForm;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions;
use crate::workbench_app::i18n::{tr, tr_in};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::git_log_lsp::W9Msg;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::PopupKind;
use crate::workbench_app::theme::UiTheme;

fn key_press(state: &mut WorkbenchState, vk: u32) {
    let _ = handle_platform_event(state, &key_down(vk, 0));
}

fn type_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_platform_event(state, &text_input(text));
}

fn wait_for(root: &Path, state: &WorkbenchState, mut pred: impl FnMut(&Path) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            c.git_log_mut().drain_async_git_until_idle(Duration::from_millis(80));
        }
        if pred(root) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    false
}

fn open_branch_state(root: &Path) -> WorkbenchState {
    let mut wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.ensure_branch_inventory_loaded();
    let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
    let mut state = WorkbenchState::new(controller, kpui::prelude::WindowId::INVALID);
    state.shell.open_popup = Some(PopupKind::Branch);
    state
}

fn expand_branch_submenu_labels(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    branch_name: &str,
) -> Vec<String> {
    let list_node = NodeKey::from_str("kode/popup/menu").child(40).child(10);
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or_else(|| panic!("slots"));
    let text_key = slots
        .iter()
        .find(|slot| session.runtime.kernel().committed_text(session.scopes.overlay, slot) == Some(branch_name))
        .map(|slot| slot.key)
        .unwrap_or_else(|| panic!("missing {branch_name} branch row text"));
    let row_key = slots
        .iter()
        .find(|slot| slot.key.child(2) == text_key && slot.key != list_node)
        .map(|slot| slot.key)
        .unwrap_or_else(|| panic!("missing {branch_name} branch row container"));
    let toggle_idx = slots
        .iter()
        .position(|s| s.key == row_key.child(25))
        .unwrap_or_else(|| panic!("missing submenu toggle for {branch_name}"));
    session.activate_in(session.scopes.overlay, toggle_idx).unwrap_or_else(|e| panic!("expand submenu: {e}"));
    let expanded = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or_else(|| panic!("expanded"));
    (0..expanded.len())
        .filter_map(|idx| {
            let (role, label) = session.runtime.kernel().committed_a11y(session.scopes.overlay, idx as u32)?;
            (role == SemanticRole::MenuItem).then_some(label.to_owned())
        })
        .collect()
}

fn has_toast(session: &crate::fixture::WorkbenchSession<HeadlessHost>, expected: ToastSeverity) -> bool {
    let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    st.0.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == expected)
}

fn intern_ref(session: &crate::fixture::WorkbenchSession<HeadlessHost>, full_ref: &str) -> u64 {
    session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.paths.borrow_mut().intern(full_ref)
}

#[test]
fn all_four_new_submenu_actions_execute_real_git_operations() {
    let mut ws = TempWorkspace::new("submenu-4");
    let repo = ws.mkdir("app");
    init_git_repo(&repo);
    let bare = ws.path().join("remote.git");
    ws.add_extra_cleanup(bare.clone());
    run_git(ws.path(), &["init", "--bare", bare.to_str().unwrap_or_default()]);
    run_git(&repo, &["remote", "add", "origin", bare.to_str().unwrap_or_default()]);
    run_git(&repo, &["checkout", "-b", "feature/src"]);
    fs::write(repo.join("base.txt"), "base\nfeature line\n").unwrap_or_else(|e| panic!("w: {e}"));
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "feature commit"]);
    run_git(&repo, &["checkout", "main"]);

    let mut state = make_state(&repo);
    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_new_branch_from_here(&mut state, "refs/heads/feature/src");
    assert!(state.shell.new_branch_open);
    assert_eq!(state.shell.w6.pending_branch_base.as_ref().map(|(a, b)| (a.as_str(), b.as_str())), Some(("refs/heads/feature/src", "feature/src")));

    w22_actions::compare_branch_with_current(&mut state, "refs/heads/feature/src").unwrap_or_else(|e| panic!("compare: {e}"));
    assert!(state.controller.borrow().git_log().is_diff_active());
    assert!(state.shell.notice.as_deref().is_some_and(|n| n.contains("feature/src")));

    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_rename_branch_form(&mut state, "refs/heads/feature/src");
    assert!(matches!(state.shell.branch_flow.inline_form, Some(BranchInlineForm::RenameBranch { .. })));
    key_press(&mut state, 0x0D);
    assert!(matches!(state.shell.branch_flow.inline_form, Some(BranchInlineForm::RenameBranch { error: Some(_), .. })));
    if let Some(BranchInlineForm::RenameBranch { new_name, error, .. }) = state.shell.branch_flow.inline_form.as_mut() {
        *new_name = "feature/renamed".to_owned();
        *error = None;
    }
    key_press(&mut state, 0x0D);
    assert!(state.shell.branch_flow.inline_form.is_none());
    let branches_out = run_git(&repo, &["branch", "--list"]);
    assert!(branches_out.contains("feature/renamed") && !branches_out.contains("feature/src"));

    let pushed = w22_actions::execute_branch_push(&repo, "feature/renamed").unwrap_or_else(|e| panic!("push: {e}"));
    assert_eq!(pushed, "origin/feature/renamed");
    assert!(run_git(&bare, &["branch", "--list"]).contains("feature/renamed"));
    assert!(GitCliRepo::open(&repo).is_ok());
}

#[test]
fn submenu_emits_all_four_new_localized_actions() {
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-new-from-here"), "基于此新建分支…");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-compare-current"), "与当前分支比较");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-rename"), "重命名…");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-push-action"), "推送");

    let repo = TempGitRepo::new("submenu-emit");
    repo.create_branch("topic");
    let mut session = open_session(repo.path(), UiTheme::Dark);
    session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch)).unwrap_or_else(|e| panic!("open popup: {e}"));

    let list_node = NodeKey::from_str("kode/popup/menu").child(40).child(10);
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or_else(|| panic!("slots"));
    let toggle_idx = slots.iter().position(|s| s.key == list_node.child(102).child(25)).unwrap_or_else(|| panic!("missing submenu toggle"));
    session.activate_in(session.scopes.overlay, toggle_idx).unwrap_or_else(|e| panic!("expand submenu: {e}"));
    let expanded = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or_else(|| panic!("expanded slots"));
    let labels: Vec<String> = (0..expanded.len())
        .filter_map(|idx| {
            let (role, label) = session.runtime.kernel().committed_a11y(session.scopes.overlay, idx as u32)?;
            (role == SemanticRole::MenuItem).then_some(label.to_owned())
        })
        .collect();
    for key in ["git-branch-new-from-here", "git-branch-compare-current", "git-branch-rename", "git-branch-push-action"] {
        let expected = tr(key);
        assert!(labels.iter().any(|l| l == &expected), "missing submenu item '{expected}' in {labels:?}");
    }
}

#[test]
fn keyboard_navigation_up_down_enter_and_layered_escape() {
    let repo = TempGitRepo::new("kb-nav");
    repo.create_branch("topic");
    let mut state = make_state(repo.path());
    state.shell.open_popup = Some(PopupKind::Branch);

    type_text(&mut state, "worktree");
    let targets = {
        let c = state.controller.borrow();
        collect_nav_targets(&state.shell, c.branch_inventory(), c.active_branch_label())
    };
    assert_eq!(targets.first(), Some(&NavTarget::QuickAction(QuickActionId::NewWorktree)));
    assert_eq!(state.shell.branch_flow.selected_row, Some(0));
    key_press(&mut state, 0x28);
    assert_eq!(state.shell.branch_flow.selected_row, Some(1));
    key_press(&mut state, 0x26);
    assert_eq!(state.shell.branch_flow.selected_row, Some(0));
    key_press(&mut state, 0x0D);
    assert!(matches!(state.shell.branch_flow.inline_form, Some(BranchInlineForm::NewWorktree { .. })));

    key_press(&mut state, 0x1B);
    assert!(state.shell.branch_flow.inline_form.is_none());
    assert_eq!(state.shell.branch_filter, "worktree");
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));

    key_press(&mut state, 0x1B);
    assert!(state.shell.branch_filter.is_empty());
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));

    key_press(&mut state, 0x1B);
    assert!(state.shell.open_popup.is_none());
}

#[test]
fn branch_popup_impact_hash_tracks_filter_selection_scroll_and_collapse() {
    let repo = TempGitRepo::new("impact");
    repo.create_branch("feat/alpha");
    let mut state = open_branch_state(repo.path());

    let h0 = branch_popup_impact_hash(&state);
    assert_ne!(h0, 0);
    type_text(&mut state, "feat");
    let h_filter = branch_popup_impact_hash(&state);
    assert_ne!(h_filter, h0);
    key_press(&mut state, 0x28);
    let h_sel = branch_popup_impact_hash(&state);
    assert_ne!(h_sel, h_filter);
    state.shell.w6.branch_popup_scroll = 3;
    let h_scroll = branch_popup_impact_hash(&state);
    assert_ne!(h_scroll, h_sel);
    state.shell.w6.branch_remote_collapsed = !state.shell.w6.branch_remote_collapsed;
    assert_ne!(branch_popup_impact_hash(&state), h_scroll);
    state.shell.close_popup();
    assert_eq!(branch_popup_impact_hash(&state), 0);
}

#[test]
fn branch_popup_search_and_enter_checks_out_selected_branch_and_updates_head() {
    let repo = TempGitRepo::new("enter-co");
    repo.create_branch("feat/checkout-me");
    let mut state = open_branch_state(repo.path());

    type_text(&mut state, "checkout-me");
    let targets = {
        let c = state.controller.borrow();
        collect_nav_targets(&state.shell, c.branch_inventory(), c.active_branch_label())
    };
    let idx = targets
        .iter()
        .position(|t| matches!(t, NavTarget::BranchEntry { full_ref, is_local: true } if full_ref == "refs/heads/feat/checkout-me"))
        .unwrap_or_else(|| panic!("missing feat/checkout-me target: {targets:?}"));
    state.shell.branch_flow.selected_row = Some(idx);
    key_press(&mut state, 0x0D);
    assert!(state.shell.open_popup.is_none());
    assert!(wait_for(repo.path(), &state, |dir| {
        Command::new("git").arg("-C").arg(dir).args(["branch", "--show-current"]).output().ok()
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "feat/checkout-me")
    }));
}

#[test]
fn branch_popup_submenu_shows_merge_into_current_and_executes_merge_and_delete_rules() {
    assert!(tr_in(LocaleId::ZhCn, "git-branch-merge-into").contains("合并到"));
    let repo = TempGitRepo::new("merge-del");
    repo.git(&["checkout", "-b", "feat/to-merge"]);
    repo.write_and_commit("merged.txt", "hello from feat\n", "feat commit");
    repo.git(&["checkout", "main"]);

    let mut session = open_session(repo.path(), UiTheme::Dark);
    session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch)).unwrap_or_else(|e| panic!("open popup: {e}"));

    let labels = expand_branch_submenu_labels(&mut session, "feat/to-merge");
    assert!(labels.iter().any(|l| l == "Merge 'feat/to-merge' into 'main'"));

    let main_id = intern_ref(&session, "refs/heads/main");
    let _ = session.dispatch_message(WorkbenchMsg::W9(W9Msg::BranchDelete(main_id)));
    assert!(has_toast(&session, ToastSeverity::Error));

    let feat_id = intern_ref(&session, "refs/heads/feat/to-merge");
    session.dispatch_message(WorkbenchMsg::W9(W9Msg::BranchMerge(feat_id))).unwrap_or_else(|e| panic!("merge: {e}"));
    assert!(has_toast(&session, ToastSeverity::Success));
    let merged = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        wait_for(repo.path(), &st.0, |dir| dir.join("merged.txt").is_file())
    };
    assert!(merged);

    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        st.0.controller.borrow_mut().ensure_branch_inventory_loaded();
    }
    session.dispatch_message(WorkbenchMsg::W9(W9Msg::BranchForceDelete(feat_id))).unwrap_or_else(|e| panic!("delete merged branch: {e}"));
    let deleted = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        wait_for(repo.path(), &st.0, |dir| {
            Command::new("git").arg("-C").arg(dir).args(["branch", "--list", "feat/to-merge"]).output().ok()
                .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim().is_empty())
        })
    };
    assert!(deleted);
}

#[test]
fn opening_branch_popup_auto_focuses_filter_types_feat_enter_switches_head_and_esc_restores_focus() {
    use crate::workbench_app::messages::menu_bar::toggle_popup;
    use crate::workbench_app::shell_state::ActiveInput;

    let repo = TempGitRepo::new("auto-focus");
    repo.create_branch("feature/demo");

    let mut session = open_session(repo.path(), UiTheme::Dark);
    session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch)).unwrap_or_else(|e| panic!("open branch popup: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.shell.open_popup, Some(PopupKind::Branch));
        assert_eq!(st.0.shell.active_input, ActiveInput::BranchFilter);
    }

    let mut state = open_branch_state(repo.path());
    state.shell.close_popup();
    state.shell.activate_panel(crate::workbench_app::shell_state::PanelId::Terminal);
    state.shell.active_input = ActiveInput::Terminal;

    toggle_popup(&mut state, PopupKind::Branch).unwrap_or_else(|e| panic!("toggle open: {e}"));
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
    assert_eq!(state.shell.active_input, ActiveInput::BranchFilter);
    key_press(&mut state, 0x1B);
    assert_eq!((state.shell.open_popup, state.shell.active_input), (None, ActiveInput::Terminal));

    toggle_popup(&mut state, PopupKind::Branch).unwrap_or_else(|e| panic!("toggle reopen: {e}"));
    assert_eq!(state.shell.active_input, ActiveInput::BranchFilter);
    state.shell.w6.git_log_refs_filter_focused = true;
    type_text(&mut state, "feat");
    assert_eq!((state.shell.branch_filter.as_str(), state.shell.branch_flow.selected_row), ("feat", Some(0)));
    key_press(&mut state, 0x0D);
    assert_eq!((state.shell.open_popup, state.shell.active_input), (None, ActiveInput::Terminal));
    assert!(wait_for(repo.path(), &state, |dir| {
        Command::new("git").arg("-C").arg(dir).args(["branch", "--show-current"]).output().ok()
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "feature/demo")
    }));
}
