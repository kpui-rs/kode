// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer UX tests: `F2` stem pre-selection, `Ctrl+X` cut dimming, and `Alt+Insert` `New` popup.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kpui::kit::contrast_ratio;
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, Tx, ValueState, WindowId};

use super::new_popup::{
    NewPopupItem, close_inline_create, close_new_popup, open_new_popup, resolve_new_entry_name,
    snapshot_inline_create, snapshot_new_popup,
};
use super::{has_cut_path_mirror_for_test, set_cut_paths_mirror, set_inline_name_mirror};
use crate::explorer::ops::ExplorerMenuAction;
use crate::icons::file_icons::{EntryKind, classify_entry_icon};
use crate::icons::theme::IconThemeId;
use crate::test_support::{TempWorkspace, key_down, text_input};
use crate::workbench_app::chrome::layout::docks::explorer_selected_row_bg;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::explorer_view::{handle_key, rename_initial_selection};
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::explorer_drag::{encode_new_popup_dismiss, encode_new_popup_select};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::shell_state::PanelId;
use crate::workbench_app::theme::UiTheme;

struct ExplorerFixture(TempWorkspace);

impl ExplorerFixture {
    fn new(tag: &str) -> Self {
        let ws = TempWorkspace::new(tag);
        ws.mkdir("src");
        ws.mkdir("v1.0");
        ws.write("demo.rs", "fn demo() {}\n");
        ws.write("src/app.test.ts", "export {};\n");
        ws.write(".gitignore", "*.log\n");
        ws.write("Makefile", "all:\n");
        Self(ws)
    }

    fn path(&self) -> &std::path::Path {
        self.0.path()
    }
}

impl Drop for ExplorerFixture {
    fn drop(&mut self) {
        let _ = close_new_popup();
        let _ = close_inline_create();
        set_cut_paths_mirror(Vec::new());
        set_inline_name_mirror(None);
    }
}

fn settle(controller: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        controller.poll_explorer();
        if !controller.explorer_has_pending() {
            return;
        }
        std::thread::yield_now();
    }
}

fn make_explorer_state(root: &std::path::Path) -> ValueState<WorkbenchState> {
    let mut wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut wb);
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    state.0.shell.activate_panel(PanelId::Project);
    state.0.shell.w6.explorer_tree_focused = true;
    state.0.shell.viewport_width = 1280.0;
    state.0.shell.viewport_height = 820.0;
    state
}

fn dispatch(state: &mut ValueState<WorkbenchState>, msg: WorkbenchMsg) {
    reduce_workbench(state, msg, &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
}

fn send_key(state: &mut WorkbenchState, vk: u32, mods: u16) -> bool {
    handle_platform_input(state, &key_down(vk, mods))
}

fn send_text(state: &mut WorkbenchState, text: &str) -> bool {
    handle_platform_input(state, &text_input(text))
}

#[test]
fn f2_rename_initial_selection_matches_stem_rules_and_nav_clears_selection() {
    for (name, is_dir, expected) in [
        ("demo.rs", false, (0, 4)),
        ("app.test.ts", false, (0, 8)),
        ("archive.tar.gz", false, (0, 11)),
        (".gitignore", false, (0, 10)),
        (".env", false, (0, 4)),
        ("Makefile", false, (0, 8)),
        ("LICENSE", false, (0, 7)),
        ("v1.0", true, (0, 4)),
        ("src", true, (0, 3)),
    ] {
        assert_eq!(rename_initial_selection(name, is_dir), expected, "case {name}");
    }

    let fx = ExplorerFixture::new("f2-stem");
    let mut state = make_explorer_state(fx.path());
    state.0.controller.borrow_mut().select_explorer_path("demo.rs".to_owned());
    assert_eq!(handle_key(&mut state.0, 0x71, 0), Some(true));
    let parts = state.0.controller.borrow().explorer_ops().name_input().map(|i| (i.selection_range(), i.selected_text().to_owned()));
    assert_eq!(parts, Some(((0, 4), "demo".to_owned())));

    assert!(send_text(&mut state.0, "main"));
    assert_eq!(state.0.controller.borrow().explorer_ops().name_input().map(|i| i.text().to_owned()), Some("main.rs".to_owned()));
    assert!(send_key(&mut state.0, 0x1B, 0));
    for nav_vk in [0x25_u32, 0x27, 0x24, 0x23] {
        assert_eq!(handle_key(&mut state.0, 0x71, 0), Some(true));
        assert!(send_key(&mut state.0, nav_vk, 0));
        let (s, e) = state.0.controller.borrow().explorer_ops().name_input().unwrap_or_else(|| panic!("missing inline input")).selection_range();
        assert_eq!(s, e, "vk=0x{nav_vk:x} must collapse selection");
        assert!(send_key(&mut state.0, 0x1B, 0));
    }
    state.0.controller.borrow_mut().select_explorer_path("v1.0".to_owned());
    assert_eq!(handle_key(&mut state.0, 0x71, 0), Some(true));
    assert_eq!(state.0.controller.borrow().explorer_ops().name_input().map(|i| i.selection_range()), Some((0, 4)));
}

#[test]
fn ctrl_x_dims_icon_and_label_on_dark_and_light_and_clears_on_escape_copy_or_paste() {
    let fx = ExplorerFixture::new("cut-dim");
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        let sel_bg = explorer_selected_row_bg(theme, colors);
        assert!(contrast_ratio(colors.text_dim, colors.dock) >= 4.5, "{theme:?} dim on dock");
        if theme == UiTheme::Light {
            assert!(contrast_ratio(colors.text_dim, sel_bg) >= 4.5);
            assert!(contrast_ratio(colors.text_body, sel_bg) > contrast_ratio(colors.text_dim, sel_bg));
        } else {
            assert!(contrast_ratio(colors.text_dim, sel_bg) >= 3.5);
            assert!(contrast_ratio(kpui::types::Color::WHITE, sel_bg) > contrast_ratio(colors.text_dim, sel_bg));
        }
    }

    let mut session = crate::fixture::create_workbench_runtime(&kode_core::WorkbenchSettings::default(), HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))), fx.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("runtime: {e}"));
    let demo_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("demo.rs");
    session.dispatch_message(WorkbenchMsg::OpenExplorerMenu(demo_id)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ExplorerMenuAction(ExplorerMenuAction::Cut as u64)).unwrap_or_else(|e| panic!("{e}"));
    assert!(has_cut_path_mirror_for_test("demo.rs"));
    let _ = session.runtime.rebuild_frame();
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let rk = session.controller.borrow_mut().view().explorer_rows.iter().find(|r| r.path == "demo.rs").map(|r| r.key).unwrap_or_else(|| panic!("missing demo.rs row"));
    let node = kpui::prelude::NodeKey::from_row(rk);
    let icon_slot = slots.iter().find(|sl| sl.key == node.child(3)).unwrap_or_else(|| panic!("missing demo.rs icon slot"));
    let label_slot = slots.iter().find(|sl| sl.key == node.child(4)).unwrap_or_else(|| panic!("missing demo.rs label slot"));
    let emitted_theme = session.runtime.kernel().committed_icon_source(session.scopes.left, icon_slot).and_then(|src| {
        let b = src.asset_key().as_bytes();
        IconThemeId::from_namespace(u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])).map(|(t, _)| t)
    });
    let _ = classify_entry_icon("demo.rs", EntryKind::File);
    assert_eq!(emitted_theme, Some(IconThemeId::Minimal));
    let table = session.runtime.style_table();
    let palette = crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::KodeDark);
    let expected_dim = UiTheme::Dark.colors().text_dim;
    assert_eq!(table.resolve(icon_slot.style, kpui::types::StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}")).foreground(), expected_dim);
    assert_eq!(table.resolve(label_slot.style, kpui::types::StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}")).foreground(), expected_dim);
    drop(session);

    let mut state = make_explorer_state(fx.path());
    state.0.controller.borrow_mut().select_explorer_path("demo.rs".to_owned());
    assert_eq!(handle_key(&mut state.0, 0x58, 2), Some(true));
    assert!(state.0.shell.w6.explorer_clipboard_cut && has_cut_path_mirror_for_test("demo.rs"));
    assert!(send_key(&mut state.0, 0x1B, 0));
    assert!(!state.0.shell.w6.explorer_clipboard_cut && !has_cut_path_mirror_for_test("demo.rs"));

    assert_eq!(handle_key(&mut state.0, 0x58, 2), Some(true));
    assert_eq!(handle_key(&mut state.0, 0x43, 2), Some(true));
    assert!(!state.0.shell.w6.explorer_clipboard_cut && !has_cut_path_mirror_for_test("demo.rs"));

    assert_eq!(handle_key(&mut state.0, 0x58, 2), Some(true));
    state.0.controller.borrow_mut().select_explorer_path("src".to_owned());
    assert_eq!(handle_key(&mut state.0, 0x56, 2), Some(true));
    assert!(!state.0.shell.w6.explorer_clipboard_cut && !has_cut_path_mirror_for_test("demo.rs"));
    assert!(fx.path().join("src/demo.rs").exists());
}

#[test]
fn alt_insert_new_popup_navigates_creates_file_dir_rust_file_and_dismisses() {
    let fx = ExplorerFixture::new("alt-insert");
    assert_eq!(resolve_new_entry_name("helper", true), "helper.rs");
    assert_eq!(resolve_new_entry_name("helper.rs", true), "helper.rs");
    assert_eq!(resolve_new_entry_name("notes.md", true), "notes.md");
    assert_eq!(resolve_new_entry_name("helper", false), "helper");

    let mut session = crate::fixture::create_workbench_runtime(&kode_core::WorkbenchSettings::default(), HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))), fx.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("runtime: {e}"));
    open_new_popup("src".to_owned(), 64.0, 96.0);
    let _ = session.runtime.rebuild_frame();
    let overlay_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let labels: Vec<String> = overlay_slots.iter().enumerate().filter_map(|(i, _)| match session.runtime.kernel().committed_a11y(session.scopes.overlay, i as u32) {
        Some((SemanticRole::MenuItem, n)) => Some(n.to_owned()),
        _ => None,
    }).collect();
    for item in NewPopupItem::ALL {
        assert!(labels.contains(&item.label()), "missing {:?} in {labels:?}", item.label());
    }
    let _ = close_new_popup();
    drop(session);

    let mut state = make_explorer_state(fx.path());
    state.0.controller.borrow_mut().select_explorer_path("src".to_owned());
    assert_eq!(handle_key(&mut state.0, 0x2D, 4), Some(true));
    let popup = snapshot_new_popup().unwrap_or_else(|| panic!("expected New popup"));
    assert_eq!((popup.selected_index, popup.base_dir.as_str()), (0, "src"));
    assert_eq!(handle_key(&mut state.0, 0x26, 0), Some(true));
    assert_eq!(snapshot_new_popup().map(|p| p.selected_index), Some(2));
    assert_eq!(handle_key(&mut state.0, 0x28, 0), Some(true));
    assert_eq!(snapshot_new_popup().map(|p| p.selected_index), Some(0));
    assert!(send_key(&mut state.0, 0x1B, 0) && snapshot_new_popup().is_none());
    assert_eq!(handle_key(&mut state.0, 0x2D, 4), Some(true));
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_new_popup_dismiss()));
    assert!(snapshot_new_popup().is_none());

    assert_eq!(handle_key(&mut state.0, 0x2D, 4), Some(true));
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_new_popup_select(0)));
    assert!(send_text(&mut state.0, "hello.txt") && handle_key(&mut state.0, 0x0D, 0) == Some(true));
    assert!(fx.path().join("src/hello.txt").is_file());

    assert_eq!(handle_key(&mut state.0, 0x2D, 4), Some(true));
    assert!(handle_key(&mut state.0, 0x28, 0) == Some(true) && handle_key(&mut state.0, 0x0D, 0) == Some(true));
    assert!(send_text(&mut state.0, "subpkg") && handle_key(&mut state.0, 0x0D, 0) == Some(true));
    assert!(fx.path().join("src/subpkg").is_dir());

    state.0.controller.borrow_mut().select_explorer_path("src".to_owned());
    assert!(handle_key(&mut state.0, 0x2D, 4) == Some(true) && handle_key(&mut state.0, 0x26, 0) == Some(true) && handle_key(&mut state.0, 0x0D, 0) == Some(true));
    assert_eq!(snapshot_inline_create().unwrap_or_else(|| panic!("expected inline create")).selection_parts(), ("", "untitled", ".rs"));
    assert!(send_text(&mut state.0, "widget") && handle_key(&mut state.0, 0x0D, 0) == Some(true));
    assert!(fx.path().join("src/widget.rs").is_file());

    state.0.controller.borrow_mut().select_explorer_path("src".to_owned());
    assert_eq!(handle_key(&mut state.0, 0x2D, 4), Some(true));
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_new_popup_select(2)));
    assert!(handle_key(&mut state.0, 0x41, 2) == Some(true) && send_text(&mut state.0, "helper") && handle_key(&mut state.0, 0x0D, 0) == Some(true));
    assert!(fx.path().join("src/helper.rs").is_file());

    assert_eq!(handle_key(&mut state.0, 0x2D, 4), Some(true));
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_new_popup_select(0)));
    assert!(send_text(&mut state.0, "ghost.txt") && send_key(&mut state.0, 0x1B, 0));
    assert!(snapshot_inline_create().is_none() && !fx.path().join("src/ghost.txt").exists());
}

#[test]
fn alt_insert_after_click_file_folder_and_alt_1_invalidates_overlay_and_left() {
    use crate::workbench_app::input::invalidation::{EventInvalidationExtras, classify_platform_invalidation};
    use crate::workbench_app::messages::explorer_drag::encode_row_click;
    use crate::workbench_app::messages::impact::ImpactSnapshot;
    use crate::workbench_app::regions::{REGION_LEFT, REGION_OVERLAY};

    let fx = ExplorerFixture::new("alt-ins-inv");
    let mut state = make_explorer_state(fx.path());
    let demo_id = state.0.paths.borrow_mut().intern("demo.rs");
    let src_id = state.0.paths.borrow_mut().intern("src");
    let alt_ins_ev = key_down(0x2D, 4);
    let extras = EventInvalidationExtras { rebuild: true, ..EventInvalidationExtras::default() };

    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(demo_id, false)));
    assert!(state.0.shell.w6.explorer_tree_focused);
    let before = ImpactSnapshot::capture(&state.0);
    assert!(handle_platform_input(&mut state.0, &alt_ins_ev));
    let after = ImpactSnapshot::capture(&state.0);
    assert_eq!(snapshot_new_popup().unwrap_or_else(|| panic!("Alt+Insert after file click")).base_dir, "");
    assert!(classify_platform_invalidation(&alt_ins_ev, &before, &after, extras).work_for(REGION_OVERLAY).is_some());

    let before_enter = ImpactSnapshot::capture(&state.0);
    assert!(send_key(&mut state.0, 0x0D, 0));
    let after_enter = ImpactSnapshot::capture(&state.0);
    let inv_enter = classify_platform_invalidation(&alt_ins_ev, &before_enter, &after_enter, extras);
    assert!(inv_enter.work_for(REGION_OVERLAY).is_some() && inv_enter.work_for(REGION_LEFT).is_some());
    assert!(send_key(&mut state.0, 0x1B, 0));

    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(src_id, true)));
    let before_dir = ImpactSnapshot::capture(&state.0);
    assert!(handle_platform_input(&mut state.0, &alt_ins_ev));
    let after_dir = ImpactSnapshot::capture(&state.0);
    assert_eq!(snapshot_new_popup().map(|p| p.base_dir), Some("src".to_owned()));
    assert!(classify_platform_invalidation(&alt_ins_ev, &before_dir, &after_dir, extras).work_for(REGION_OVERLAY).is_some());
    assert!(send_key(&mut state.0, 0x1B, 0));

    state.0.shell.focus_editor();
    assert!(!state.0.shell.w6.explorer_tree_focused);
    assert!(send_key(&mut state.0, 0x31, 4) && state.0.shell.w6.explorer_tree_focused);
    assert!(handle_platform_input(&mut state.0, &alt_ins_ev) && snapshot_new_popup().is_some());
}

#[test]
fn f2_inline_rename_uses_fit_content_zero_gap_selection_and_visible_caret() {
    use kpui::style::Sizing;

    let fx = ExplorerFixture::new("f2-gap-fix");
    let mut session = crate::fixture::create_workbench_runtime(&kode_core::WorkbenchSettings::default(), HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))), fx.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("runtime: {e}"));
    let demo_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("demo.rs");
    session.dispatch_message(WorkbenchMsg::OpenExplorerMenu(demo_id)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ExplorerMenuAction(ExplorerMenuAction::Rename as u64)).unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let rk = session.controller.borrow_mut().view().explorer_rows.iter().find(|r| r.path == "demo.rs").map(|r| r.key).unwrap_or_else(|| panic!("missing demo.rs row"));
    let rename_node = kpui::prelude::NodeKey::from_row(rk).child(4);
    let table = session.runtime.style_table();
    let palette = crate::workbench_app::theme::palette_for_preset(crate::theme::KodeThemeId::KodeDark);
    let input_res = table.resolve(slots.iter().find(|s| s.key == rename_node).unwrap_or_else(|| panic!("missing rename input")).style, kpui::types::StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}"));
    let sel_res = table.resolve(slots.iter().find(|s| s.key == rename_node.child(2)).unwrap_or_else(|| panic!("missing selection box")).style, kpui::types::StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}"));
    let caret_res = table.resolve(slots.iter().find(|s| s.key == rename_node.child(4)).unwrap_or_else(|| panic!("missing caret bar")).style, kpui::types::StateMask::NONE, &palette).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(input_res.layout().gap(), Px(0.0));
    assert_eq!(sel_res.layout().width(), Sizing::FitContent);
    assert_eq!((sel_res.layout().padding().left, sel_res.layout().padding().right, sel_res.layout().gap()), (Px(0.0), Px(0.0), Px(0.0)));
    assert!(caret_res.background().to_rgba8_premul()[3] > 0);
    assert_ne!(sel_res.background(), kpui::types::Color::TRANSPARENT);
}
