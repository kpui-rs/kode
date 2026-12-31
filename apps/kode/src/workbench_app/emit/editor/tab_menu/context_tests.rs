// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 9 tests for Tab right-click context menu on regular and Diff tabs with UIA roles.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_git::DiffCompareMode;
use kpui::platform::{MockPlatformHost, PlatformCommand, PlatformHost, WindowConfig};
use kpui::prelude::{NodeKey, Px, SemanticRole, Size, WindowId};

use super::{
    DIFF_TAB_MENU_VIEW_RAW, TAB_MENU_CARD_KEY, TAB_MENU_WIDTH_PX, TabContextMenuAction,
    TabContextMenuState, clamp_menu_origin, tab_menu_height_px,
};
use crate::workbench_app::controller::split_groups::EditorGroupId;
use kode_core::services::ViewId;
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_W9_TAB_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct TabTestHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: MockPlatformHost,
}

impl kpui::host::RuntimeHost for TabTestHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(self.window_id)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
        Some(&mut self.platform)
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for TabTestHost {}

fn init_repo() -> std::path::PathBuf {
    let id = NEXT_W9_TAB_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w9-tab-menu-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    for args in [
        &["init", "--quiet", "-b", "main"][..],
        &["config", "user.name", "Kode W9"][..],
        &["config", "user.email", "w9@kode.local"][..],
    ] {
        let out = Command::new("git")
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success());
    }
    std::fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.join("b.rs"), "fn b() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let out = Command::new("git")
        .current_dir(&dir)
        .args(["add", "."])
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(out.status.success());
    let out = Command::new("git")
        .current_dir(&dir)
        .args(["commit", "--quiet", "-m", "init"])
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(out.status.success());
    std::fs::write(dir.join("a.rs"), "fn a() { 1; }\n").unwrap_or_else(|e| panic!("{e}"));
    dir
}

fn open_session(root: &Path) -> crate::fixture::WorkbenchSession<TabTestHost> {
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut platform = MockPlatformHost::new();
    let window_id = platform
        .create_window(WindowConfig::new("w9-tab-menu", viewport))
        .unwrap_or_else(|e| panic!("{e}"));
    let host = TabTestHost {
        window_id,
        viewport,
        platform,
    };
    create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        root,
        window_id,
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn diff_tab_enablement_rules_keep_core_actions_available() {
    let mut state = TabContextMenuState::closed();
    state.open_diff_at("a.rs", Some((300.0, 60.0)));
    assert!(state.is_open());
    assert!(state.is_diff);
    for allowed in [
        TabContextMenuAction::Close,
        TabContextMenuAction::CloseOthers,
        TabContextMenuAction::CloseAll,
        TabContextMenuAction::OpenInSecondarySplit,
        TabContextMenuAction::CopyPath,
    ] {
        assert!(allowed.is_enabled(&state), "{allowed:?} must be enabled on Diff tab");
    }
    for disabled in [
        TabContextMenuAction::TogglePin,
        TabContextMenuAction::Rename,
        TabContextMenuAction::CloseToLeft,
        TabContextMenuAction::CloseToRight,
        TabContextMenuAction::CloseSaved,
        TabContextMenuAction::MoveToNewWindow,
    ] {
        assert!(!disabled.is_enabled(&state), "{disabled:?} must be disabled on Diff tab");
    }
}

#[test]
fn regular_and_diff_tabs_expose_secondary_click_and_menuitem_a11y() {
    let root = init_repo();
    let mut session = open_session(&root);
    let (id_a, id_b) = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut paths = state.0.paths.borrow_mut();
        (paths.intern("a.rs"), paths.intern("b.rs"))
    };
    session.dispatch_message(WorkbenchMsg::OpenFile(id_a)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::OpenFile(id_b)).unwrap_or_else(|e| panic!("{e}"));
    let view_a = session.controller.borrow().live_tab_view_ids()[0];
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));

    assert_regular_tab_menu(&mut session, view_a);
    assert_diff_tab_menu(&mut session);
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}

fn assert_secondary_binding(
    session: &crate::fixture::WorkbenchSession<TabTestHost>,
    tab_key: NodeKey,
    label: &str,
) {
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or(&[]);
    let (idx, _) = slots
        .iter()
        .enumerate()
        .find(|(_, s)| s.key == tab_key)
        .unwrap_or_else(|| panic!("missing {label} slot"));
    assert!(
        session.runtime.kernel().committed_secondary_action_binding(session.scopes.editor, idx as u32, 0).is_some(),
        "{label} must bind on_secondary_click"
    );
}

fn assert_regular_tab_menu(session: &mut crate::fixture::WorkbenchSession<TabTestHost>, view_a: u64) {
    assert_secondary_binding(session, NodeKey::from_str("kode/editor/tabbar").child(1).child(view_a), "regular tab");
    session.dispatch_message(WorkbenchMsg::OpenTabMenu(ViewId::new(view_a))).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let overlay_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let (card_idx, _) = overlay_slots
        .iter()
        .enumerate()
        .find(|(_, slot)| slot.key == TAB_MENU_CARD_KEY)
        .unwrap_or_else(|| panic!("missing tab menu card slot"));
    assert_eq!(
        session.runtime.kernel().committed_a11y(session.scopes.overlay, card_idx as u32),
        Some((SemanticRole::Menu, "Tab Context Menu")),
        "tab menu card must expose SemanticRole::Menu"
    );
    let roles: Vec<String> = overlay_slots
        .iter()
        .enumerate()
        .filter(|(_, slot)| slot.key != TAB_MENU_CARD_KEY)
        .filter_map(|(idx, _)| match session.runtime.kernel().committed_a11y(session.scopes.overlay, idx as u32) {
            Some((SemanticRole::MenuItem, name)) => Some(name.to_owned()),
            _ => None,
        })
        .collect();
    for required in ["Close", "Close Others", "Close All", "Split Right", "Copy Path"] {
        assert!(roles.iter().any(|r| r == required), "missing MenuItem {required:?} in {roles:?}");
    }
    let mut direct_state = crate::workbench_app::messages::WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    direct_state.shell.w6.tab_menu.open_at(ViewId::new(view_a), EditorGroupId::Primary, "a.rs", Some((180.0, 60.0)));
    crate::workbench_app::messages::search_quick_open::reduce_tab_context_action(&mut direct_state, TabContextMenuAction::CopyPath).unwrap_or_else(|e| panic!("{e}"));
    assert!(direct_state.pending_commands.iter().any(|cmd| matches!(cmd, PlatformCommand::SetClipboardText { text } if text.ends_with("a.rs") && !text.starts_with(r"\\?\") && !text.starts_with("//?/"))));
    direct_state.pending_commands.clear();
    direct_state.shell.w6.tab_menu.open_at(ViewId::new(view_a), EditorGroupId::Primary, r"\\?\C:\foo\bar.rs", Some((180.0, 60.0)));
    crate::workbench_app::messages::search_quick_open::reduce_tab_context_action(&mut direct_state, TabContextMenuAction::CopyPath).unwrap_or_else(|e| panic!("{e}"));
    assert!(direct_state.pending_commands.iter().any(|cmd| matches!(cmd, PlatformCommand::SetClipboardText { text } if text == r"C:\foo\bar.rs")));
    direct_state.pending_commands.clear();
    let ws_root = session.controller.borrow().workspace_root_str();
    let abs_a = format!(r"{ws_root}\a.rs");
    direct_state.shell.w6.tab_menu.open_at(ViewId::new(view_a), EditorGroupId::Primary, &abs_a, Some((180.0, 60.0)));
    crate::workbench_app::messages::search_quick_open::reduce_tab_context_action(&mut direct_state, TabContextMenuAction::CopyRelativePath).unwrap_or_else(|e| panic!("{e}"));
    assert!(direct_state.pending_commands.iter().any(|cmd| matches!(cmd, PlatformCommand::SetClipboardText { text } if text == "a.rs")));
    session.dispatch_message(WorkbenchMsg::CloseOverlays).unwrap_or_else(|e| panic!("{e}"));
}

fn assert_diff_tab_menu(session: &mut crate::fixture::WorkbenchSession<TabTestHost>) {
    session.controller.borrow_mut().git_log_mut().open_diff_path("a.rs", DiffCompareMode::IndexVsWorktree).unwrap_or_else(|e| panic!("{e}"));
    session.controller.borrow_mut().sync_diff_active();
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert_secondary_binding(session, NodeKey::from_str("kode/editor/tabbar").child(1).child(998_000), "Diff tab");
    session.dispatch_message(WorkbenchMsg::OpenTabMenu(ViewId::new(DIFF_TAB_MENU_VIEW_RAW))).unwrap_or_else(|e| panic!("{e}"));
    assert!(session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.w6.tab_menu.is_diff);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let diff_overlay = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    assert!(
        diff_overlay.iter().enumerate().any(|(idx, slot)| {
            slot.flags & kpui::kernel::SlotFlags::DISABLED != 0
                && matches!(
                    session.runtime.kernel().committed_a11y_meta(session.scopes.overlay, idx as u32),
                    Some((SemanticRole::MenuItem, _, Some("disabled"), _))
                )
        }),
        "disabled Diff tab menu rows must expose SlotFlags::DISABLED and a11y_value=disabled"
    );
    let tabs_before_diff_close = session.controller.borrow().live_tab_view_ids().len();
    session.dispatch_message(WorkbenchMsg::TabContextAction(TabContextMenuAction::Close.raw())).unwrap_or_else(|e| panic!("{e}"));
    assert!(!session.controller.borrow().git_log().is_diff_active());
    assert_eq!(session.controller.borrow().live_tab_view_ids().len(), tabs_before_diff_close);
}

#[test]
fn menu_actions_round_trip_and_expose_shortcuts() {
    assert_eq!(TabContextMenuAction::Close.shortcut(), "Ctrl+F4");
    assert_eq!(TabContextMenuAction::Rename.shortcut(), "Shift+F6");
    for action in TabContextMenuAction::ALL {
        assert_eq!(TabContextMenuAction::from_raw(action.raw()), Some(action));
    }
    assert_eq!(TabContextMenuAction::from_raw(99), None);
}

#[test]
fn state_open_close_and_path_enablement() {
    let mut state = TabContextMenuState::closed();
    assert!(!state.is_open());
    state.open_at(
        ViewId::new(7),
        EditorGroupId::Secondary,
        "src/main.rs",
        Some((120.0, 48.0)),
    );
    assert!(state.is_open());
    assert!(TabContextMenuAction::CopyPath.is_enabled(&state));
    assert!(TabContextMenuAction::CopyRelativePath.is_enabled(&state));
    assert!(TabContextMenuAction::Rename.is_enabled(&state));
    state.open_at(ViewId::new(8), EditorGroupId::Primary, "", None);
    assert!(!TabContextMenuAction::CopyPath.is_enabled(&state));
    assert!(!TabContextMenuAction::Rename.is_enabled(&state));
    assert!(TabContextMenuAction::TogglePin.is_enabled(&state));
    state.close();
    assert!(!state.is_open());
}

#[test]
fn clamp_menu_origin_keeps_card_inside_viewport() {
    let vp = Size::new(Px(1280.0), Px(720.0));
    let status_h = crate::workbench_app::chrome::tokens::STATUS_HEIGHT;
    let menu_h = tab_menu_height_px();
    let edge = clamp_menu_origin(Some((1250.0, 700.0)), vp, 1.0);
    assert!(edge.x.0 >= 0.0 && edge.y.0 >= 0.0);
    assert!(edge.x.0 + TAB_MENU_WIDTH_PX <= vp.width.0 + 0.5);
    assert!(edge.y.0 + menu_h <= vp.height.0 - status_h + 0.5);
}

#[test]
fn clamp_menu_origin_bottom_right_never_overlaps_status_bar() {
    let vp = Size::new(Px(1280.0), Px(720.0));
    let status_h = crate::workbench_app::chrome::tokens::STATUS_HEIGHT;
    let menu_h = tab_menu_height_px();
    assert!((menu_h - 471.0).abs() < 0.01, "expected 15 items + 3 dividers height 471px, got {menu_h}");
    let edge = clamp_menu_origin(Some((1279.0, 719.0)), vp, 1.25);
    assert!(edge.x.0 >= 0.0 && edge.y.0 >= 0.0);
    assert!(edge.x.0 + TAB_MENU_WIDTH_PX <= vp.width.0 + 0.5);
    assert!(
        edge.y.0 + menu_h <= vp.height.0 - status_h + 0.5,
        "menu bottom ({}) must stay above status bar top ({})",
        edge.y.0 + menu_h,
        vp.height.0 - status_h
    );
}

fn open_four_tabs(
    root: &Path,
) -> (
    crate::workbench_app::messages::WorkbenchState,
    Vec<(ViewId, String)>,
) {
    for name in ["c.rs", "d.rs"] {
        std::fs::write(root.join(name), format!("fn {}() {{}}\n", &name[..1]))
            .unwrap_or_else(|e| panic!("write {name}: {e}"));
    }
    let mut wb = crate::workbench_app::controller::KodeWorkbench::new(root)
        .unwrap_or_else(|e| panic!("wb: {e}"));
    let mut opened = Vec::new();
    for name in ["a.rs", "b.rs", "c.rs", "d.rs"] {
        let vid = wb.open_file(name).unwrap_or_else(|e| panic!("open {name}: {e}")).view_id();
        opened.push((vid, name.to_owned()));
    }
    let mut platform = MockPlatformHost::new();
    let window_id = platform
        .create_window(WindowConfig::new("tab-ops", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("{e}"));
    let state = crate::workbench_app::messages::WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        window_id,
    );
    (state, opened)
}

fn run_tab_action(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    target_view: ViewId,
    path: &str,
    action: TabContextMenuAction,
) {
    state
        .shell
        .w6
        .tab_menu
        .open_at(target_view, EditorGroupId::Primary, path, Some((180.0, 56.0)));
    crate::workbench_app::messages::search_quick_open::reduce_tab_context_action(state, action)
        .unwrap_or_else(|e| panic!("{action:?}: {e}"));
    assert!(!state.shell.w6.tab_menu.is_open(), "{action:?} must close menu");
}

#[test]
fn inactive_tab_close_others_right_saved_all_and_reveal_operate_on_clicked_tab() {
    let root = init_repo();
    let (mut state, tabs) = open_four_tabs(&root);
    // Active tab is d.rs; right-click inactive b.rs for CloseToRight.
    let initial = state.controller.borrow().live_tab_view_ids();
    let (vid_a, vid_b, vid_c, vid_d) = (tabs[0].0, tabs[1].0, tabs[2].0, tabs[3].0);
    run_tab_action(&mut state, vid_b, "b.rs", TabContextMenuAction::CloseToRight);
    let mut expected_after_right = initial.iter().copied().filter(|&id| id != vid_c.raw() && id != vid_d.raw()).collect::<Vec<_>>();
    expected_after_right.retain(|_| true);
    assert_eq!(
        state.controller.borrow().live_tab_view_ids(),
        expected_after_right,
        "CloseToRight on inactive b.rs must close c.rs and d.rs"
    );
    assert_eq!(state.controller.borrow().active_view_id(), Some(vid_b));

    // Reopen c.rs, copy path & reveal inactive a.rs while b.rs stays active.
    let _ = state.controller.borrow_mut().open_file("c.rs").unwrap_or_else(|e| panic!("{e}"));
    state.controller.borrow_mut().activate_view(vid_b).unwrap_or_else(|e| panic!("{e}"));
    state.pending_commands.clear();
    run_tab_action(&mut state, vid_a, "a.rs", TabContextMenuAction::CopyPath);
    assert!(state.pending_commands.iter().any(|cmd| {
        matches!(cmd, PlatformCommand::SetClipboardText { text } if text.ends_with("a.rs"))
    }));
    state.pending_commands.clear();
    run_tab_action(&mut state, vid_a, "a.rs", TabContextMenuAction::RevealInExplorer);
    assert!(state.pending_commands.iter().any(|cmd| {
        matches!(cmd, PlatformCommand::RevealInFileManager { path, .. } if path.ends_with("a.rs"))
    }));
    assert_eq!(state.controller.borrow().active_view_id(), Some(vid_b));

    // CloseOthers on inactive a.rs keeps only a.rs.
    run_tab_action(&mut state, vid_a, "a.rs", TabContextMenuAction::CloseOthers);
    assert_eq!(state.controller.borrow().live_tab_view_ids(), vec![vid_a.raw()]);
    assert_eq!(state.controller.borrow().active_view_id(), Some(vid_a));

    // CloseAll closes the last clean tab.
    let _ = (vid_c, vid_d);
    run_tab_action(&mut state, vid_a, "a.rs", TabContextMenuAction::CloseAll);
    assert!(state.controller.borrow().live_tab_view_ids().is_empty());
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn close_saved_and_close_all_preserve_dirty_tabs_without_overwriting_blocker() {
    let root = init_repo();
    let (mut state, tabs) = open_four_tabs(&root);
    let (vid_a, vid_b, vid_c, vid_d) = (tabs[0].0, tabs[1].0, tabs[2].0, tabs[3].0);
    // Dirty b.rs and c.rs; keep a.rs and d.rs clean.
    {
        let mut c = state.controller.borrow_mut();
        c.activate_view(vid_b).unwrap_or_else(|e| panic!("{e}"));
        c.insert_text_at_cursor("// unsaved b\n").unwrap_or_else(|e| panic!("{e}"));
        c.activate_view(vid_c).unwrap_or_else(|e| panic!("{e}"));
        c.insert_text_at_cursor("// unsaved c\n").unwrap_or_else(|e| panic!("{e}"));
        c.activate_view(vid_d).unwrap_or_else(|e| panic!("{e}"));
    }

    // CloseSaved keeps dirty b.rs and c.rs and removes clean a.rs and d.rs.
    run_tab_action(&mut state, vid_a, "a.rs", TabContextMenuAction::CloseSaved);
    assert_eq!(
        state.controller.borrow().live_tab_view_ids(),
        vec![vid_b.raw(), vid_c.raw()]
    );
    assert!(state.controller.borrow().pending_close_report().is_none());

    // CloseAll with two dirty tabs raises the blocker for the FIRST dirty tab (b.rs) and keeps both alive.
    run_tab_action(&mut state, vid_b, "b.rs", TabContextMenuAction::CloseAll);
    assert_eq!(
        state.controller.borrow().live_tab_view_ids(),
        vec![vid_b.raw(), vid_c.raw()]
    );
    assert_eq!(state.controller.borrow().pending_close_tab(), Some(vid_b));
    assert!(state.controller.borrow().pending_close_report().is_some());
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn tab_menu_renders_real_dividers_and_split_right_targets_inactive_tab() {
    let root = init_repo();
    let mut session = open_session(&root);
    let (id_a, id_b) = {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut paths = state.0.paths.borrow_mut();
        (paths.intern("a.rs"), paths.intern("b.rs"))
    };
    session.dispatch_message(WorkbenchMsg::OpenFile(id_a)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::OpenFile(id_b)).unwrap_or_else(|e| panic!("{e}"));
    let view_a = session
        .controller
        .borrow()
        .live_tab_view_ids()
        .into_iter()
        .map(ViewId::new)
        .find(|&vid| session.controller.borrow().display_path_for_view(vid).as_deref() == Some("a.rs"))
        .unwrap_or_else(|| panic!("missing a.rs tab"));
    session.dispatch_message(WorkbenchMsg::OpenTabMenu(view_a)).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));

    let overlay_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let sep_slots: Vec<_> = overlay_slots
        .iter()
        .filter(|s| s.key != TAB_MENU_CARD_KEY)
        .filter(|s| {
            session
                .runtime
                .style_table()
                .get(s.style)
                .is_ok_and(|st| st.layout().height() == kpui::prelude::Sizing::Fixed(Px(1.0)))
        })
        .collect();
    assert!(
        sep_slots.len() >= 3,
        "tab context menu must render crisp 1px group dividers (found {})",
        sep_slots.len()
    );

    // Trigger Split Right on inactive tab a.rs and confirm secondary pane opens a.rs.
    session
        .dispatch_message(WorkbenchMsg::TabContextAction(
            TabContextMenuAction::OpenInSecondarySplit.raw(),
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    let ctrl = session.controller.borrow();
    assert!(ctrl.split_layout().split_active);
    let sec_active = ctrl.split_layout().secondary.active_view.unwrap_or_else(|| panic!("no secondary view"));
    assert_eq!(ctrl.display_path_for_view(sec_active).as_deref(), Some("a.rs"));
    drop(ctrl);
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
}
