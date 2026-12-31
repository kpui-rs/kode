// @author kongweiguang
#![deny(unsafe_code)]

//! Committed-slot regression tests for the pager-free virtualized Branch Picker popup.

use crate::fixture::create_workbench_runtime_with_settings;
use kode_core::WorkbenchSettings;
use kpui::prelude::{
    AppRuntime, AppSetup, Application, HeadlessHost, NodeKey, Px, Size, SlotWriter, ValueState,
    WindowId,
};
use kpui::types::ScopeId;

use super::tests::UiTempRepo;
use super::*;
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::shell_state::{PopupKind, SettingsState};

/// Builds a disposable Git repository with `count` extra local branches for scroll tests.
fn branch_fixture_repo(label: &str, count: usize) -> UiTempRepo {
    let tmp = UiTempRepo::new(label);
    tmp.write("base.txt", "base\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "base"]);
    for i in 0..count {
        tmp.git(&["branch", &format!("b-{i:02}")]);
    }
    tmp
}

/// Builds a real runtime whose initial branch popup is pre-scrolled to `scroll`.
fn scrolled_branch_runtime(
    tmp: &UiTempRepo,
    scroll: usize,
) -> (AppRuntime<ScrolledBranchApp, HeadlessHost>, ScopeId) {
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&tmp.root)
            .unwrap_or_else(|e| panic!("open workbench: {e}")),
    ));
    controller.borrow_mut().ensure_branch_inventory_loaded();
    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(std::rc::Rc::clone(&controller), &WorkbenchSettings::new())
        .with_regions(
            std::rc::Rc::clone(&scopes_cell),
            std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
        );
    let app = ScrolledBranchApp { inner, scroll };
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut runtime =
        AppRuntime::new(app, host).unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let scope = runtime
        .create_scope()
        .unwrap_or_else(|e| panic!("scope: {e}"));
    runtime
        .bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope)
        .unwrap_or_else(|e| panic!("bind overlay: {e}"));
    let dummy = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: dummy,
        topbar: dummy,
        left: dummy,
        editor: dummy,
        bottom: dummy,
        right: dummy,
        status: dummy,
        overlay: scope,
    }));
    runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("frame: {e}"));
    (runtime, scope)
}

/// Minimal application wrapper seeding `branch_popup_scroll` before the first emitted frame.
struct ScrolledBranchApp {
    inner: WorkbenchApp,
    scroll: usize,
}

impl Application for ScrolledBranchApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;

    fn initial_state(&self) -> Self::State {
        let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
        state.0.shell.open_popup = Some(PopupKind::Branch);
        state.0.shell.w6.branch_popup_scroll = self.scroll;
        state
    }

    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.inner, setup)
    }

    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
    }

    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

/// Ensures the pager row is gone and only the bounded virtual branch window is emitted.
#[test]
fn branch_popup_has_no_arrow_pager_and_renders_only_the_visible_window() {
    let tmp = branch_fixture_repo("branch-window", 28);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &tmp.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("open branch popup: {e}"));
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing slots"));
    let texts: Vec<String> = slots
        .iter()
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_text(session.scopes.overlay, slot)
                .map(str::to_string)
        })
        .collect();
    assert!(!texts.iter().any(|text| text == "↑" || text == "↓"));
    assert!(!texts.iter().any(|text| text.contains(" / ")));

    let list_node = NodeKey::from_str("kode/popup/menu").child(40).child(10);
    let visible = branch_visible_rows(820.0, false);
    assert!(visible > 1 && visible < 30);
    for index in 0..visible {
        assert!(
            slots
                .iter()
                .any(|slot| slot.key == list_node.child(100 + index as u64)),
            "missing virtual branch row {index}"
        );
    }
    assert!(
        !slots
            .iter()
            .any(|slot| slot.key == list_node.child(100 + visible as u64)),
        "row beyond the bounded window leaked into the frame"
    );
    assert!(
        slots
            .iter()
            .any(|slot| slot.key == list_node.child(900_000)),
        "overflowing branch list must emit the proportional overlay scrollbar"
    );
}

/// Proves the emitted branch window starts exactly at the persisted `branch_popup_scroll` row.
#[test]
fn branch_popup_renders_the_slice_starting_at_persisted_scroll() {
    let tmp = branch_fixture_repo("branch-scroll", 28);
    let (runtime, scope) = scrolled_branch_runtime(&tmp, 7);
    let slots = runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_else(|| panic!("missing slots"));
    let list_node = NodeKey::from_str("kode/popup/menu").child(40).child(10);
    assert!(
        slots.iter().any(|slot| slot.key == list_node.child(107)),
        "first visible virtual row must be absolute index 7"
    );
    assert!(
        !slots.iter().any(|slot| slot.key == list_node.child(100)),
        "rows before branch_popup_scroll must not be emitted"
    );
    assert!(
        slots
            .iter()
            .any(|slot| slot.key == list_node.child(900_000)),
        "scrolled overflow list must keep its overlay scrollbar"
    );
}

#[test]
fn feature_visual_baseline_is_not_truncated_with_submenu_chevron() {
    let name = "feature/visual-baseline";
    let max_no_gutter = branch_name_max_chars(BranchRowBudget {
        show_submenu_chevron: true,
        ..BranchRowBudget::default()
    });
    let max_with_gutter = branch_name_max_chars(BranchRowBudget {
        show_submenu_chevron: true,
        has_scrollbar_gutter: true,
        ..BranchRowBudget::default()
    });
    assert!(
        max_no_gutter >= name.chars().count(),
        "expected >= {} chars without gutter, got {max_no_gutter}",
        name.chars().count()
    );
    assert!(
        max_with_gutter >= name.chars().count(),
        "expected >= {} chars with gutter, got {max_with_gutter}",
        name.chars().count()
    );
    assert_eq!(truncate_branch_name(name, max_no_gutter), name);
    assert_eq!(truncate_branch_name(name, max_with_gutter), name);
}

#[test]
fn branch_popup_matches_idea_header_actions_and_expandable_submenu() {
    let tmp = branch_fixture_repo("branch-idea-submenu", 2);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &tmp.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("open branch popup: {e}"));
    let popup = NodeKey::from_str("kode/popup/menu");
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    // Header omits redundant Fetch icon (child 4) and keeps Settings gear (child 5) with quick strip below.
    assert!(!slots.iter().any(|s| s.key == popup.child(1).child(4)));
    assert!(slots.iter().any(|s| s.key == popup.child(1).child(5)));
    let texts: Vec<String> = slots
        .iter()
        .filter_map(|slot| {
            session
                .runtime
                .kernel()
                .committed_text(session.scopes.overlay, slot)
                .map(str::to_string)
        })
        .collect();
    assert!(!texts.iter().any(|t| t == "Git Log"));
    assert!(texts.iter().any(|t| t.contains("Checkout Tag or Revision")));

    // First inactive row has clean `>` toggle (child 25) and NO permanent delete/favorite clutter.
    let list_node = popup.child(40).child(10);
    let row = list_node.child(102);
    assert!(!slots.iter().any(|s| s.key == row.child(20)));
    assert!(!slots.iter().any(|s| s.key == row.child(22)));
    assert!(!slots.iter().any(|s| s.key == row.child(23)));
    let toggle_idx = slots
        .iter()
        .position(|s| s.key == row.child(25))
        .unwrap_or_else(|| panic!("missing submenu toggle >"));
    session
        .activate_in(session.scopes.overlay, toggle_idx)
        .unwrap_or_else(|e| panic!("click submenu toggle: {e}"));
    let expanded_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing expanded overlay slots"));
    assert!(
        expanded_slots.iter().any(|s| s.key == row.child(900)),
        "clicking > must expand the branch action submenu"
    );
}

#[test]
fn branch_popup_localizes_checkout_tag_and_submenu_labels_in_zh_cn() {
    use crate::workbench_app::i18n::tr_in;
    use kode_core::i18n::LocaleId;

    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-checkout-tag"), "检出标签或修订…");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-checkout"), "检出");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-fav-add"), "添加到收藏");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-fav-remove"), "取消收藏");
    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-already-exists"), "分支已存在");
}

fn find_branch_row_slot(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    scope: ScopeId,
    list_node: NodeKey,
    branch_name: &str,
) -> (NodeKey, usize) {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let text_key = slots
        .iter()
        .find(|slot| session.runtime.kernel().committed_text(scope, slot) == Some(branch_name))
        .map(|slot| slot.key)
        .unwrap_or_else(|| panic!("missing {branch_name} branch row text"));
    let row_idx = slots
        .iter()
        .position(|slot| slot.key.child(2) == text_key && slot.key != list_node)
        .unwrap_or_else(|| panic!("missing {branch_name} branch row container"));
    (slots[row_idx].key, row_idx)
}

#[test]
fn clicking_non_current_branch_row_opens_menu_and_checkout_switches_real_repo() {
    let tmp = UiTempRepo::new("branch-row-checkout");
    tmp.write("base.txt", "base\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "base"]);
    tmp.git(&["checkout", "-b", "feat/w12-topic"]);

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &tmp.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::Branch))
        .unwrap_or_else(|e| panic!("open branch popup: {e}"));

    let list_node = NodeKey::from_str("kode/popup/menu").child(40).child(10);
    let (main_row_key, main_row_slot_idx) =
        find_branch_row_slot(&session, session.scopes.overlay, list_node, "main");
    session
        .activate_in(session.scopes.overlay, main_row_slot_idx)
        .unwrap_or_else(|e| panic!("click main row: {e}"));

    let expanded = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing expanded overlay slots"));
    let submenu_idx = expanded
        .iter()
        .position(|slot| slot.key == main_row_key.child(900))
        .unwrap_or_else(|| panic!("clicking main row must open submenu"));
    let (submenu_role, _) = session
        .runtime
        .kernel()
        .committed_a11y(session.scopes.overlay, submenu_idx as u32)
        .unwrap_or_else(|| panic!("submenu must expose a11y metadata"));
    assert_eq!(submenu_role, SemanticRole::Menu);

    let checkout_label = tr("git-branch-checkout");
    assert_eq!(checkout_label, "Checkout");
    let checkout_idx = (0..expanded.len())
        .find(|&idx| {
            session
                .runtime
                .kernel()
                .committed_a11y(session.scopes.overlay, idx as u32)
                .is_some_and(|(role, label)| {
                    role == SemanticRole::MenuItem && label == checkout_label
                })
        })
        .unwrap_or_else(|| panic!("submenu must expose Checkout MenuItem"));

    session
        .activate_in(session.scopes.overlay, checkout_idx)
        .unwrap_or_else(|e| panic!("click Checkout item: {e}"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut switched = false;
    while std::time::Instant::now() < deadline {
        session
            .controller
            .borrow_mut()
            .git_log_mut()
            .drain_async_git_until_idle(std::time::Duration::from_millis(100));
        if tmp.git(&["branch", "--show-current"]).trim() == "main" {
            switched = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(switched, "Checkout MenuItem must switch real git repo to main");
}

#[test]
fn wave21_repo_palette_is_deterministic_by_name() {
    let expected = [
        0xFF4D_8A5A, 0xFF6E_63B5, 0xFF3F_8E85, 0xFF8C_539E, 0xFF8D_5E46,
        0xFF8A_7643, 0xFF8A_566B, 0xFF2B_8C5B, 0xFF4C_7BBF, 0xFF7D_6E5D,
    ];
    assert_eq!(widgets::GIT_REPO_BADGE_PALETTE, expected);
    let repos = ["kpui", "kode", "kpui-docs", ".github"];
    assert_eq!(widgets::repo_badge_color_in_workspace_u32(".github", repos), 0xFF4D_8A5A);
    assert_eq!(widgets::repo_badge_color_in_workspace_u32("kode", repos), 0xFF6E_63B5);
    assert_eq!(widgets::repo_badge_color_in_workspace_u32("kpui", repos), 0xFF3F_8E85);
    assert_eq!(widgets::repo_badge_color_in_workspace_u32("KPUI-DOCS", repos), 0xFF8C_539E);
    assert!(expected.contains(&widgets::repo_badge_color_in_workspace_u32("solo", [])));
}

#[test]
fn wave21_popup_emits_two_action_sections_multi_repo_squares_and_amber_head_tag() {
    use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
    use crate::workbench_app::i18n::tr_in;
    use kode_core::i18n::LocaleId;

    assert_eq!(tr_in(LocaleId::ZhCn, "git-branch-action-new-worktree"), "新建工作树…");
    assert!(
        tr_in(LocaleId::EnUs, "git-branch-local-in-repo").contains("Local Branches in")
    );
    assert!(
        tr_in(LocaleId::ZhCn, "git-branch-local-in-repo").contains("中的本地分支")
    );

    let tmp = branch_fixture_repo("w21-popup-layout", 1);
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&tmp.root)
            .unwrap_or_else(|e| panic!("open workbench: {e}")),
    ));
    controller.borrow_mut().ensure_branch_inventory_loaded();
    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(std::rc::Rc::clone(&controller), &WorkbenchSettings::new())
        .with_regions(
            std::rc::Rc::clone(&scopes_cell),
            std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
        );
    struct MultiSeedApp(WorkbenchApp);
    impl Application for MultiSeedApp {
        type State = ValueState<WorkbenchState>;
        type Message = WorkbenchMsg;
        type Routes = WorkbenchRoutes;
        fn initial_state(&self) -> Self::State {
            let mut s = <WorkbenchApp as Application>::initial_state(&self.0);
            s.0.shell.open_popup = Some(PopupKind::Branch);
            s.0.shell.w6.git_multi.active_index = Some(0);
            s.0.shell.w6.git_multi.repos = vec![
                GitRepoUiEntry {
                    index: 0,
                    name: "kode".to_owned(),
                    branch: "main".to_owned(),
                    is_active: true,
                    ..GitRepoUiEntry::default()
                },
                GitRepoUiEntry {
                    index: 1,
                    name: "kpui".to_owned(),
                    branch: "main".to_owned(),
                    ..GitRepoUiEntry::default()
                },
            ];
            s
        }
        fn register(&mut self, setup: &mut AppSetup<'_, Self::State, Self::Message>) -> Result<Self::Routes, kpui::kernel::RegisterError> {
            <WorkbenchApp as Application>::register(&mut self.0, setup)
        }
        fn emit(&self, state: &Self::State, routes: &Self::Routes, scope: ScopeId, writer: &mut SlotWriter) {
            <WorkbenchApp as Application>::emit(&self.0, state, routes, scope, writer);
        }
        fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
            <WorkbenchApp as Application>::reducer()
        }
    }
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut rt = AppRuntime::new(MultiSeedApp(inner), host).unwrap_or_else(|e| panic!("rt: {e}"));
    let scope = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope).unwrap_or_else(|e| panic!("bind: {e}"));
    let d = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes { root: d, topbar: d, left: d, editor: d, bottom: d, right: d, status: d, overlay: scope }));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    let slots = rt.kernel().committed_scope_slots(scope).unwrap_or_else(|| panic!("slots"));
    let texts: Vec<String> = slots.iter().filter_map(|s| rt.kernel().committed_text(scope, s).map(str::to_string)).collect();
    for expected in ["Update Project…", "Ctrl+T", "Commit…", "Ctrl+K", "Push…", "Ctrl+Shift+K", "New Branch…", "Ctrl+Alt+N", "New Worktree…", "Checkout Tag or Revision…", "kode", "kpui", "Local Branches in kode"] {
        assert!(texts.iter().any(|t| t == expected), "missing expected popup text: {expected}; got {texts:?}");
    }
    let popup = NodeKey::from_str("kode/popup/menu");
    let first_repo_square = popup.child(40).child(70_000).child(10).child(6).child(1);
    assert!(slots.iter().any(|s| s.key == first_repo_square), "missing 12x12 repo badge canvas");
    let sq_slot = slots.iter().find(|s| s.key == first_repo_square).unwrap_or_else(|| panic!("square"));
    let sq_cmds = rt.kernel().committed_canvas_commands(scope, sq_slot).unwrap_or_else(|| panic!("canvas cmds"));
    assert!(matches!(sq_cmds.first(), Some(kpui::types::VectorCommand::FillPolygon { color, .. }) if *color == widgets::argb_to_color(widgets::repo_badge_color_in_workspace_u32("kode", ["kode", "kpui"]))));
    let hdr_slot = slots.iter().find(|s| s.key == popup.child(1).child(4).child(1)).unwrap_or_else(|| panic!("header update"));
    let hdr_cmds = rt.kernel().committed_canvas_commands(scope, hdr_slot).unwrap_or_else(|| panic!("hdr cmds"));
    assert_eq!(hdr_cmds.len(), 2, "HeaderUpdate must be a single down-left arrow + bracket");
}
