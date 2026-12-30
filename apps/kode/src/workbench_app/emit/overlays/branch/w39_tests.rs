// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 39 real-temp-git-repo tests for Branch popup search filtering, `REGION_OVERLAY`
//! invalidation hashing, Enter checkout, merge-into-current, and delete-HEAD blocking.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, NodeKey, Px, SemanticRole, Size, WindowId};

use super::branch_popup_impact_hash;
use super::super::branch_actions::nav::{NavTarget, collect_nav_targets};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::i18n::tr_in;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::git_log_lsp::W9Msg;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{PopupKind, SettingsState};

static W39_SEQ: AtomicU64 = AtomicU64::new(1);

struct W39Repo {
    root: PathBuf,
}

impl W39Repo {
    fn new(label: &str) -> Self {
        let seq = W39_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w39-branch-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self { root };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Alice"]);
        repo.git(&["config", "user.email", "alice@example.com"]);
        repo.write("base.txt", "base\n");
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-m", "init"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, rel: &str, text: &str) {
        fs::write(self.root.join(rel), text.as_bytes()).unwrap_or_else(|e| panic!("write: {e}"));
    }

    fn wait_for(&self, state: &WorkbenchState, mut pred: impl FnMut(&Path) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(mut c) = state.controller.try_borrow_mut() {
                c.git_log_mut()
                    .drain_async_git_until_idle(Duration::from_millis(80));
            }
            if pred(&self.root) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        false
    }
}

impl Drop for W39Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn type_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_platform_event(
        state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: text.to_owned(),
            from_ime: false,
        },
    );
}

fn key_press(state: &mut WorkbenchState, vk: u32) {
    let _ = handle_platform_event(
        state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: 0,
        },
    );
}

fn open_state(root: &Path) -> WorkbenchState {
    let mut wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.ensure_branch_inventory_loaded();
    let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state.shell.open_popup = Some(PopupKind::Branch);
    state
}

#[test]
fn branch_popup_impact_hash_tracks_filter_selection_scroll_and_collapse() {
    let repo = W39Repo::new("impact");
    repo.git(&["branch", "feat/alpha"]);
    let mut state = open_state(&repo.root);

    let h0 = branch_popup_impact_hash(&state);
    assert_ne!(h0, 0);

    type_text(&mut state, "feat");
    let h_filter = branch_popup_impact_hash(&state);
    assert_ne!(h_filter, h0, "filter text must invalidate REGION_OVERLAY");

    key_press(&mut state, 0x28); // Down
    let h_sel = branch_popup_impact_hash(&state);
    assert_ne!(h_sel, h_filter, "selected_row must invalidate REGION_OVERLAY");

    state.shell.w6.branch_popup_scroll = 3;
    let h_scroll = branch_popup_impact_hash(&state);
    assert_ne!(h_scroll, h_sel, "scroll offset must invalidate REGION_OVERLAY");

    state.shell.w6.branch_remote_collapsed = !state.shell.w6.branch_remote_collapsed;
    let h_collapse = branch_popup_impact_hash(&state);
    assert_ne!(h_collapse, h_scroll, "remote collapse must invalidate REGION_OVERLAY");

    state.shell.close_popup();
    assert_eq!(branch_popup_impact_hash(&state), 0, "closed popup must hash to 0");
}

#[test]
fn branch_popup_search_and_enter_checks_out_selected_branch_and_updates_head() {
    let repo = W39Repo::new("enter-co");
    repo.git(&["branch", "feat/checkout-me"]);
    let mut state = open_state(&repo.root);

    type_text(&mut state, "checkout-me");
    let targets = {
        let c = state.controller.borrow();
        collect_nav_targets(&state.shell, c.branch_inventory(), c.active_branch_label())
    };
    assert!(
        targets.iter().any(|t| matches!(
            t,
            NavTarget::BranchEntry { full_ref, is_local: true } if full_ref == "refs/heads/feat/checkout-me"
        )),
        "filtered targets must include feat/checkout-me: {targets:?}"
    );
    let idx = targets
        .iter()
        .position(|t| matches!(t, NavTarget::BranchEntry { full_ref, .. } if full_ref == "refs/heads/feat/checkout-me"))
        .unwrap_or_else(|| panic!("missing target index"));
    state.shell.branch_flow.selected_row = Some(idx);

    key_press(&mut state, 0x0D); // Enter
    assert!(
        state.shell.open_popup.is_none(),
        "Enter on non-current branch must close popup and start checkout"
    );
    let switched = repo.wait_for(&state, |dir| {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["branch", "--show-current"])
            .output()
            .ok()
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "feat/checkout-me")
    });
    assert!(switched, "Enter checkout must switch HEAD to feat/checkout-me");
}

fn expand_branch_submenu_labels(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    branch_name: &str,
) -> Vec<String> {
    let list_node = NodeKey::from_str("kode/popup/menu").child(40).child(10);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("slots"));
    let text_key = slots
        .iter()
        .find(|slot| {
            session
                .runtime
                .kernel()
                .committed_text(session.scopes.overlay, slot)
                == Some(branch_name)
        })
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
    session
        .activate_in(session.scopes.overlay, toggle_idx)
        .unwrap_or_else(|e| panic!("expand submenu: {e}"));
    let expanded = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("expanded"));
    (0..expanded.len())
        .filter_map(|idx| {
            let (role, label) = session
                .runtime
                .kernel()
                .committed_a11y(session.scopes.overlay, idx as u32)?;
            (role == SemanticRole::MenuItem).then_some(label.to_owned())
        })
        .collect()
}

fn has_toast(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    expected: ToastSeverity,
) -> bool {
    let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let (toasts, _) = st.0.shell.notifications.visible_toasts();
    toasts.iter().any(|t| t.severity == expected)
}

fn intern_ref(session: &crate::fixture::WorkbenchSession<HeadlessHost>, full_ref: &str) -> u64 {
    session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern(full_ref)
}

#[test]
fn branch_popup_submenu_shows_merge_into_current_and_executes_merge_and_delete_rules() {
    assert!(
        tr_in(LocaleId::ZhCn, "git-branch-merge-into").contains("合并到"),
        "expected zh-CN merge-into translation"
    );
    let repo = W39Repo::new("merge-del");
    repo.git(&["checkout", "-b", "feat/to-merge"]);
    repo.write("merged.txt", "hello from feat\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "feat commit"]);
    repo.git(&["checkout", "main"]);

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &repo.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("open popup: {e}"));

    let labels = expand_branch_submenu_labels(&mut session, "feat/to-merge");
    assert!(
        labels.iter().any(|l| l == "Merge 'feat/to-merge' into 'main'"),
        "expected Merge 'feat/to-merge' into 'main' in {labels:?}"
    );

    // Deleting current HEAD branch ('main') must be blocked with ToastSeverity::Error.
    let main_id = intern_ref(&session, "refs/heads/main");
    let _ = session.dispatch_message(WorkbenchMsg::W9(W9Msg::BranchDelete(main_id)));
    assert!(
        has_toast(&session, ToastSeverity::Error),
        "deleting current HEAD must emit ToastSeverity::Error"
    );

    // Merging 'feat/to-merge' into 'main' emits Success toast and merges the file into HEAD.
    let feat_id = intern_ref(&session, "refs/heads/feat/to-merge");
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::BranchMerge(feat_id)))
        .unwrap_or_else(|e| panic!("merge: {e}"));
    assert!(
        has_toast(&session, ToastSeverity::Success),
        "merging branch must emit ToastSeverity::Success"
    );
    let merged = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        repo.wait_for(&st.0, |dir| dir.join("merged.txt").is_file())
    };
    assert!(merged, "merged.txt must exist after BranchMerge");

    // Now that feat/to-merge is merged into main, deleting it succeeds.
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        st.0.controller.borrow_mut().ensure_branch_inventory_loaded();
    }
    session
        .dispatch_message(WorkbenchMsg::W9(W9Msg::BranchForceDelete(feat_id)))
        .unwrap_or_else(|e| panic!("delete merged branch: {e}"));
    let deleted = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        repo.wait_for(&st.0, |dir| {
            Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["branch", "--list", "feat/to-merge"])
                .output()
                .ok()
                .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim().is_empty())
        })
    };
    assert!(deleted, "feat/to-merge must be deleted after BranchForceDelete");
}

#[test]
fn opening_branch_popup_auto_focuses_filter_types_feat_enter_switches_head_and_esc_restores_focus() {
    use crate::workbench_app::messages::menu_bar::toggle_popup;
    use crate::workbench_app::shell_state::ActiveInput;

    let repo = W39Repo::new("auto-focus");
    repo.git(&["branch", "feature/demo"]);

    // 1. Verify real WorkbenchSession TogglePopup(Branch) immediately sets ActiveInput::BranchFilter.
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &repo.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("open branch popup: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.shell.open_popup, Some(PopupKind::Branch));
        assert_eq!(st.0.shell.active_input, ActiveInput::BranchFilter);
    }

    // 2. Drive open -> Esc restores prior focus -> reopen -> type "feat" -> Enter switches HEAD.
    let mut state = open_state(&repo.root);
    state.shell.close_popup();
    state.shell.activate_panel(crate::workbench_app::shell_state::PanelId::Terminal);
    state.shell.active_input = ActiveInput::Terminal;

    toggle_popup(&mut state, PopupKind::Branch).unwrap_or_else(|e| panic!("toggle open: {e}"));
    assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
    assert_eq!(state.shell.active_input, ActiveInput::BranchFilter);

    key_press(&mut state, 0x1B);
    assert_eq!(state.shell.open_popup, None);
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);

    toggle_popup(&mut state, PopupKind::Branch).unwrap_or_else(|e| panic!("toggle reopen: {e}"));
    assert_eq!(state.shell.active_input, ActiveInput::BranchFilter);
    // Lingering Git Log refs filter focus must never steal keystrokes from open Branch Popup.
    state.shell.w6.git_log_refs_filter_focused = true;
    type_text(&mut state, "feat");
    assert_eq!(state.shell.branch_filter, "feat");
    assert_eq!(state.shell.branch_flow.selected_row, Some(0));
    key_press(&mut state, 0x0D);
    assert_eq!(state.shell.open_popup, None);
    assert_eq!(state.shell.active_input, ActiveInput::Terminal);

    let switched = repo.wait_for(&state, |dir| {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["branch", "--show-current"])
            .output()
            .ok()
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "feature/demo")
    });
    assert!(
        switched,
        "typing 'feat' + Enter immediately after opening Branch Popup must switch HEAD to feature/demo"
    );
}
