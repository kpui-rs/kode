// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated multi-repo Branch Popup tests covering active targeting, quick-action strip
//! layout/a11y, `Git -> Console` attribution, editor-tab sync, toasts, and contrast clamping.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kode_git::{DiscoveredRepo, GitCliRepo, discover_workspace_repos, list_worktrees};
use kpui::kit::contrast_ratio;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Point, Px, Rect, SemanticRole, Size,
    SlotWriter, ValueState, WindowId,
};
use kpui::types::ScopeId;

use super::super::branch_actions::BRANCH_LIST_WIDTH_PX;
use super::quick_strip::{STRIP_ICON_TEXT_GAP_PX, compute_strip_button_widths};
use crate::test_support::{TempGitRepo, TempWorkspace, init_git_repo, key_down, make_state, open_session, run_git, text_input};
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::branch_ops::apply_pending_branch_flow;
use crate::workbench_app::controller::git_commit::branch_ops::ui::BranchInlineForm;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions::{
    self, ACTION_QUICK_FETCH, dispatch_tagged_branch_action, encode_branch_action,
};
use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
use crate::workbench_app::emit::overlays::context_menu::popup_origin_below;
use crate::workbench_app::i18n::{tr, tr_in};
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::git_log_lsp::W9Msg;
use crate::workbench_app::messages::menu_bar::toggle_popup;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::services::notifications::{GIT_BG_PROGRESS_KEY, ToastSeverity};
use crate::workbench_app::shell_state::PopupKind;
use crate::workbench_app::theme::UiTheme;

fn key_press(state: &mut WorkbenchState, vk: u32) {
    let _ = handle_platform_event(state, &key_down(vk, 0));
}

fn type_text(state: &mut WorkbenchState, text: &str) {
    let _ = handle_platform_event(state, &text_input(text));
}

fn poll_branch_flow_until(state: &mut WorkbenchState, mut pred: impl FnMut(&WorkbenchState) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            c.git_log_mut().drain_async_git_until_idle(Duration::from_millis(80));
        }
        let _ = apply_pending_branch_flow(state);
        if pred(state) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

struct SeededBranchApp {
    inner: WorkbenchApp,
    repos: Vec<GitRepoUiEntry>,
}

impl Application for SeededBranchApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;
    fn initial_state(&self) -> Self::State {
        let mut s = <WorkbenchApp as Application>::initial_state(&self.inner);
        s.0.shell.open_popup = Some(PopupKind::Branch);
        s.0.shell.w6.git_multi.active_index = Some(self.repos.iter().position(|r| r.is_active).unwrap_or(0));
        s.0.shell.w6.git_multi.repos = self.repos.clone();
        s
    }
    fn register(&mut self, setup: &mut AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }
    fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) {
        <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

fn build_seeded_runtime(root: &Path, repos: Vec<GitRepoUiEntry>) -> (AppRuntime<SeededBranchApp, HeadlessHost>, ScopeId) {
    let controller = std::rc::Rc::new(std::cell::RefCell::new(KodeWorkbench::new(root).unwrap_or_else(|e| panic!("open wb: {e}"))));
    controller.borrow_mut().ensure_branch_inventory_loaded();
    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(std::rc::Rc::clone(&controller), &WorkbenchSettings::new())
        .with_regions(std::rc::Rc::clone(&scopes_cell), std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()));
    let mut rt = AppRuntime::new(SeededBranchApp { inner, repos }, HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)))).unwrap_or_else(|e| panic!("rt: {e}"));
    let scope = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope).unwrap_or_else(|e| panic!("bind: {e}"));
    let d = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes { root: d, topbar: d, left: d, editor: d, bottom: d, right: d, status: d, overlay: scope }));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    (rt, scope)
}

#[test]
fn multi_repo_branch_ops_target_active_sub_repo_not_workspace_root() {
    let mut ws = TempWorkspace::new("multi-target");
    init_git_repo(&ws.mkdir("repo-a"));
    let repo_b = ws.mkdir("repo-b");
    init_git_repo(&repo_b);
    run_git(&repo_b, &["checkout", "-b", "topic-b"]);
    fs::write(repo_b.join("b.txt"), "from topic b\n").unwrap_or_else(|e| panic!("write b: {e}"));
    run_git(&repo_b, &["add", "-A"]);
    run_git(&repo_b, &["commit", "-m", "topic b"]);
    run_git(&repo_b, &["tag", "v2.0"]);
    run_git(&repo_b, &["checkout", "main"]);
    run_git(&repo_b, &["checkout", "-b", "rebase-target"]);
    fs::write(repo_b.join("r.txt"), "rebase\n").unwrap_or_else(|e| panic!("write r: {e}"));
    run_git(&repo_b, &["add", "-A"]);
    run_git(&repo_b, &["commit", "-m", "rebase target"]);
    run_git(&repo_b, &["checkout", "main"]);

    let discovered: Vec<DiscoveredRepo> = discover_workspace_repos(ws.path(), 2);
    assert_eq!(discovered.len(), 2);
    let idx_b = discovered.iter().position(|r| r.name == "repo-b").unwrap_or_else(|| panic!("missing repo-b"));

    let mut state = make_state(ws.path());
    {
        let mut c = state.controller.borrow_mut();
        c.set_multi_repo_for_branch_test(discovered, Some(idx_b));
        assert_eq!(fs::canonicalize(c.active_branch_repo_root()).unwrap_or_else(|_| c.active_branch_repo_root()), fs::canonicalize(&repo_b).unwrap_or_else(|_| repo_b.clone()));
    }
    let ref_id = state.paths.borrow_mut().intern("refs/heads/rebase-target");
    crate::workbench_app::messages::git_log_lsp::dispatch_branch_rebase(&mut state, ref_id).unwrap_or_else(|e| panic!("rebase repo-b: {e}"));
    assert!(repo_b.join("r.txt").is_file());

    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_checkout_tag_form(&mut state);
    type_text(&mut state, "v2.0");
    key_press(&mut state, 0x0D);
    assert!(repo_b.join("b.txt").is_file() && state.shell.open_popup.is_none());

    let wt_path = ws.path().join("repo-b-wt-test");
    ws.add_extra_cleanup(wt_path.clone());
    state.shell.open_popup = Some(PopupKind::Branch);
    w22_actions::open_new_worktree_form(&mut state);
    type_text(&mut state, "feat/w22-wt");
    key_press(&mut state, 0x09);
    if let Some(BranchInlineForm::NewWorktree { path, path_edited, .. }) = state.shell.branch_flow.inline_form.as_mut() {
        *path = wt_path.display().to_string();
        *path_edited = true;
    }
    key_press(&mut state, 0x0D);
    assert!(wt_path.is_dir());
    let cli_b = GitCliRepo::open(&repo_b).unwrap_or_else(|e| panic!("open b: {e}"));
    assert!(list_worktrees(&cli_b).unwrap_or_else(|e| panic!("list wt: {e}")).iter().any(|w| w.short_branch() == Some("feat/w22-wt")));
}

#[test]
fn quick_action_strip_emits_buttons_multi_repo_caption_and_region_scrim() {
    let ws = TempWorkspace::new("strip-ui");
    init_git_repo(&ws.mkdir("repo-a"));
    init_git_repo(&ws.mkdir("repo-b"));
    let (rt, scope) = build_seeded_runtime(ws.path(), vec![
        GitRepoUiEntry { index: 0, name: "repo-a".to_owned(), branch: "main".to_owned(), is_active: false, ..GitRepoUiEntry::default() },
        GitRepoUiEntry { index: 1, name: "repo-b".to_owned(), branch: "develop".to_owned(), is_active: true, ..GitRepoUiEntry::default() },
    ]);
    let slots = rt.kernel().committed_scope_slots(scope).unwrap_or_else(|| panic!("slots"));
    assert!(slots.iter().any(|s| s.key == NodeKey::from_str("kode/popup/menu").child(4).child(1)));
    let buttons: Vec<String> = (0..slots.len()).filter_map(|i| { let (r, l) = rt.kernel().committed_a11y(scope, i as u32)?; (r == SemanticRole::Button).then_some(l.to_owned()) }).collect();
    for k in ["git-branch-action-new", "git-branch-fetch", "git-branch-pull", "git-branch-push"] {
        assert!(buttons.iter().any(|b| b == &tr(k)), "missing {k} in {buttons:?}");
        let zh = tr_in(LocaleId::ZhCn, k);
        assert!(!zh.is_empty() && !zh.contains("[[MISSING:"));
    }
    assert!(slots.iter().filter_map(|s| rt.kernel().committed_text(scope, s)).any(|t| t == "repo-b · develop"));
    let scrim_idx = slots.iter().position(|s| s.key == NodeKey::from_str("kode/popup/scrim")).unwrap_or_else(|| panic!("missing scrim"));
    assert_eq!(rt.kernel().committed_a11y(scope, scrim_idx as u32).map(|(r, _)| r), Some(SemanticRole::Region));
}

#[test]
fn quick_fetch_targets_active_repo_logs_console_and_emits_success_toast() {
    let mut ws = TempWorkspace::new("multi-fetch");
    let (repo_a, repo_b) = (ws.mkdir("repo-a"), ws.mkdir("repo-b"));
    init_git_repo(&repo_a);
    init_git_repo(&repo_b);
    for (repo, bare_name, seed_name, branch, file) in [
        (&repo_b, "bare-b.git", "seed-b", "remote-only-b", "r.txt"),
        (&repo_a, "bare-a.git", "seed-a", "remote-only-a", "a.txt"),
    ] {
        let bare = ws.path().join(bare_name);
        let seed = ws.path().join(seed_name);
        ws.add_extra_cleanup(bare.clone());
        ws.add_extra_cleanup(seed.clone());
        run_git(ws.path(), &["init", "--bare", bare.to_str().unwrap_or_default()]);
        run_git(repo, &["remote", "add", "origin", bare.to_str().unwrap_or_default()]);
        run_git(repo, &["push", "-u", "origin", "main"]);
        run_git(ws.path(), &["clone", bare.to_str().unwrap_or_default(), seed.to_str().unwrap_or_default()]);
        run_git(&seed, &["config", "user.name", "kongweiguang"]);
        run_git(&seed, &["config", "user.email", "240524885@qq.com"]);
        run_git(&seed, &["checkout", "-b", branch]);
        fs::write(seed.join(file), "remote\n").unwrap_or_else(|e| panic!("w: {e}"));
        run_git(&seed, &["add", "-A"]);
        run_git(&seed, &["commit", "-m", "remote commit"]);
        run_git(&seed, &["push", "origin", branch]);
    }
    let discovered = discover_workspace_repos(ws.path(), 2);
    let idx_b = discovered.iter().position(|r| r.name == "repo-b").unwrap_or_else(|| panic!("missing repo-b"));
    let mut wb = KodeWorkbench::new(&repo_a).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.set_multi_repo_active_keeping_stale_repo_for_test(discovered, Some(idx_b));
    let mut state = WorkbenchState::new(std::rc::Rc::new(std::cell::RefCell::new(wb)), WindowId::INVALID);
    state.shell.open_popup = Some(PopupKind::Branch);
    assert_eq!(fs::canonicalize(state.controller.borrow().active_branch_repo_root()).unwrap_or_else(|_| repo_b.clone()), fs::canonicalize(&repo_b).unwrap_or_else(|_| repo_b.clone()));
    assert!(dispatch_tagged_branch_action(&mut state, encode_branch_action(ACTION_QUICK_FETCH, 0)).unwrap_or_else(|e| panic!("quick fetch: {e}")));
    assert!(poll_branch_flow_until(&mut state, |s| s.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == ToastSeverity::Success && t.body.contains("fetch"))));
    assert!(run_git(&repo_b, &["branch", "-r"]).contains("origin/remote-only-b"));
    assert!(!run_git(&repo_a, &["branch", "-r"]).contains("origin/remote-only-a"));
    let console = state.controller.borrow().git_log().git_log_projection().console_entries;
    assert!(console.iter().any(|e| e.command_label == "git fetch --prune" && e.exit_code == Some(0) && e.repo_name == "repo-b"));
}

#[test]
fn popup_clamps_above_status_bar_and_dark_light_themes_meet_wcag_aa() {
    let vp = Size::new(Px(800.0), Px(600.0));
    let max_bottom = vp.height.0 - crate::workbench_app::chrome::tokens::STATUS_HEIGHT - kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
    let card_size = Size::new(Px(360.0), crate::workbench_app::chrome::tokens::POPUP_BRANCH_ANCHOR_H);
    let origin = popup_origin_below(Rect { origin: Point::new(Px(760.0), Px(6.0)), size: Size::new(Px(120.0), Px(34.0)) }, card_size, vp, 4.0);
    assert!(origin.x.0 + card_size.width.0 <= vp.width.0 - kpui::kit::DEFAULT_POPOVER_MARGIN_PX + 0.01);
    assert!(origin.y.0 + card_size.height.0 <= max_bottom + 0.01);
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let c = theme.colors();
        for (name, fg) in [("text_body", c.text_body), ("text_muted", c.text_muted), ("text_dim", c.text_dim), ("accent", c.accent), ("err", c.err), ("warn", c.warn)] {
            assert!(contrast_ratio(fg, c.popup) >= 4.5, "{theme:?} {name} contrast < 4.5:1");
        }
    }
}

#[test]
fn create_checkout_merge_and_delete_head_guard_emit_toasts_and_console() {
    let repo = TempGitRepo::new("full-lifecycle");
    let mut session = open_session(repo.path(), UiTheme::Dark);
    let main_id = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.paths.borrow_mut().intern("refs/heads/main");
    let _ = session.dispatch_message(WorkbenchMsg::W9(W9Msg::BranchDelete(main_id)));
    assert!(session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == ToastSeverity::Error));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    state.controller.borrow_mut().begin_create_branch_flow_in_repo(None, "feat/demo", None, true).unwrap_or_else(|e| panic!("create flow: {e}"));
    assert!(poll_branch_flow_until(&mut state, |s| s.controller.borrow().active_branch_label() == "feat/demo"));
    assert!(state.controller.borrow().git_log().git_log_projection().console_entries.iter().any(|e| e.command_label == "git checkout -b feat/demo" && e.exit_code == Some(0)));
    assert!(state.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == ToastSeverity::Success));
}

#[test]
fn strip_widths_fill_inner_width_and_popup_a11y_has_no_duplicate_actions() {
    assert!((4.0..=6.0).contains(&STRIP_ICON_TEXT_GAP_PX));
    let widths = compute_strip_button_widths(["New Branch…", "Fetch", "Pull", "Push"], BRANCH_LIST_WIDTH_PX, 4.0);
    assert!((widths.iter().sum::<f32>() + 12.0 - BRANCH_LIST_WIDTH_PX).abs() < 0.01);
    let ws = TempWorkspace::new("popup-a11y");
    let repo = ws.mkdir("repo-a");
    init_git_repo(&repo);
    let (rt, scope) = build_seeded_runtime(&repo, vec![GitRepoUiEntry { index: 0, name: "repo-a".to_owned(), branch: "main".to_owned(), is_active: true, ..GitRepoUiEntry::default() }]);
    let kernel = rt.kernel();
    let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
    let role_of = |key: NodeKey| slots.iter().position(|s| s.key == key).and_then(|idx| kernel.committed_a11y(scope, idx as u32));
    assert_eq!(role_of(NodeKey::from_str("kode/popup/scrim")).map(|(r, _)| r), Some(SemanticRole::Region));
    let menu = NodeKey::from_str("kode/popup/menu");
    assert_eq!(role_of(menu).map(|(r, _)| r), Some(SemanticRole::Menu));
    for idx in 0..4_u64 {
        assert!(slots.iter().any(|s| s.key == menu.child(4).child(10 + idx).child(3)));
    }
    let fetch_lbl = tr("git-branch-fetch");
    assert_eq!((0..slots.len()).filter_map(|i| kernel.committed_a11y(scope, i as u32)).filter(|(r, l)| *r == SemanticRole::Button && *l == fetch_lbl).count(), 1);
    let menu_items: Vec<String> = (0..slots.len()).filter_map(|i| kernel.committed_a11y(scope, i as u32)).filter(|(r, _)| *r == SemanticRole::MenuItem).map(|(_, l)| l.to_owned()).collect();
    assert!(!menu_items.iter().any(|l| l == &tr("git-branch-action-new") || l == &tr("git-branch-action-push")));
}

#[test]
fn opening_branch_popup_syncs_sub_repo_branches_and_replaces_progress_toast() {
    let ws = TempWorkspace::new("editor-repo-sync");
    let (repo_a, repo_b) = (ws.mkdir("repo-a"), ws.mkdir("repo-b"));
    init_git_repo(&repo_a);
    init_git_repo(&repo_b);
    run_git(&repo_a, &["checkout", "-q", "-b", "feat-a"]);
    run_git(&repo_b, &["checkout", "-q", "-b", "feat-b"]);
    ws.write("repo-b/b.rs", "fn main() {}\n");
    let discovered = discover_workspace_repos(ws.path(), 2);
    let idx_a = discovered.iter().position(|r| r.name == "repo-a").unwrap_or_else(|| panic!("missing repo-a"));
    let idx_b = discovered.iter().position(|r| r.name == "repo-b").unwrap_or_else(|| panic!("missing repo-b"));
    let mut wb = KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.set_multi_repo_active_keeping_stale_repo_for_test(discovered, Some(idx_a));
    wb.open_file("repo-b/b.rs").unwrap_or_else(|e| panic!("open b.rs: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::new(std::cell::RefCell::new(wb)), WindowId::INVALID);
    toggle_popup(&mut state, PopupKind::Branch).unwrap_or_else(|e| panic!("open branch popup: {e}"));
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    assert_eq!(canonical(&state.controller.borrow().active_branch_repo_root()), canonical(&repo_b));
    assert_eq!(state.shell.w6.git_multi.active_index, Some(idx_b));
    let local_names: Vec<String> = state.controller.borrow().branch_inventory().local().iter().map(|b| b.name().to_owned()).collect();
    assert!(local_names.iter().any(|n| n == "feat-b") && local_names.iter().any(|n| n == "main") && !local_names.iter().any(|n| n == "feat-a"));
    assert_eq!(state.controller.borrow().branch_inventory().current_branch(), Some("feat-b"));
    assert!(state.controller.borrow_mut().switch_active_git_repo(idx_a));
    assert_eq!(canonical(&state.controller.borrow().active_branch_repo_root()), canonical(&repo_a));

    state.shell.notifications.bridge_legacy_notice(Some("Running Fetch in background…"), 1_000);
    state.shell.notifications.push_bridged_notice_with_key(ToastSeverity::Success, "Finished git fetch", "git-branches", Some(GIT_BG_PROGRESS_KEY), 1_500);
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1);
    assert_eq!((toasts[0].severity, toasts[0].body.as_str()), (ToastSeverity::Success, "Finished git fetch"));
}
