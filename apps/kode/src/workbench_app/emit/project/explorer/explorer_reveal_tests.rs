// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer tests for compact-folder tooltips, multi-select, drag-drop highlight,
//! deep package compaction, and `Select Opened File` / `explorer.autoReveal`.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::{Duration, Instant};

use kode_core::workbench::ConfigTier5;
use kode_core::workbench::config::schema::{ConfigProblemSeverity, load_layered_config};
use kode_core::workspace::GitFileStatus;
use kpui::prelude::{HeadlessHost, Px, RowKey, SemanticRole, Size, Tx, ValueState, WindowId};

use super::explorer_row_tooltip_for_width;
use crate::explorer::ExplorerRow;
use crate::fixture::create_workbench_runtime_with_settings;
use crate::test_support::TempWorkspace;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::explorer_view::handle_key;
use crate::workbench_app::input::reconcile_explorer_reveal;
use crate::workbench_app::messages::explorer_drag::{encode_row_click, encode_toggle_auto_reveal};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind, SettingsState};

struct DeepScratch {
    ws: TempWorkspace,
}

impl DeepScratch {
    fn new(tag: &str, with_siblings: bool) -> Self {
        let ws = TempWorkspace::new(tag);
        ws.mkdir("src/main/java/ja/agent/observability");
        if with_siblings {
            ws.write("src/main/java/ja/agent/observability/App.java", "public class App {}\n");
            for i in 0..60 {
                ws.write(&format!("aa_{i:02}.rs"), "pub fn f() {}\n");
            }
            ws.write("zz_tail.rs", "pub fn tail() {}\n");
        } else {
            ws.write("alpha.rs", "pub fn alpha() {}\n");
            ws.write("beta.rs", "pub fn beta() {}\n");
            ws.write("gamma.rs", "pub fn gamma() {}\n");
        }
        Self { ws }
    }

    fn path(&self) -> &std::path::Path {
        self.ws.path()
    }
}

impl Drop for DeepScratch {
    fn drop(&mut self) {
        super::set_cut_paths_mirror(Vec::new());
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

fn dispatch(state: &mut ValueState<WorkbenchState>, msg: WorkbenchMsg) {
    reduce_workbench(state, msg, &mut Tx::new()).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn compacted_directory_tooltip_always_exposes_full_uncompacted_relative_path() {
    let row = ExplorerRow {
        key: RowKey::new(42).unwrap_or_else(|| panic!("nonzero key")),
        path: "src/main/java/ja/agent/observability".to_owned(),
        label: "main/java/ja/agent/observability".to_owned(),
        depth: 1,
        has_children: true,
        expanded: false,
        selected: false,
        status: GitFileStatus::Clean,
        dirty_descendant: false,
        badge: None,
    };
    assert_eq!(explorer_row_tooltip_for_width(220.0, &row).as_deref(), Some("src/main/java/ja/agent/observability"));
    assert_eq!(explorer_row_tooltip_for_width(600.0, &row).as_deref(), Some("src/main/java/ja/agent/observability"));
    let root = ExplorerRow { depth: 0, path: String::new(), label: "repo".to_owned(), ..row };
    assert_eq!(explorer_row_tooltip_for_width(220.0, &root), None);
}

#[test]
fn held_mods_ctrl_and_shift_row_clicks_drive_multi_select_batch_ops_and_uniform_highlight() {
    let scratch = DeepScratch::new("multiselect", false);
    let mut wb = KodeWorkbench::new(scratch.path()).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut wb);
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    state.0.shell.activate_panel(PanelId::Project);
    state.0.shell.w6.explorer_tree_focused = true;
    let alpha_id = state.0.paths.borrow_mut().intern("alpha.rs");
    let gamma_id = state.0.paths.borrow_mut().intern("gamma.rs");

    state.0.shell.held_mods = 0;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(alpha_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["alpha.rs"]);
    state.0.shell.held_mods = 2;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(gamma_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["alpha.rs", "gamma.rs"]);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(alpha_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["gamma.rs"]);

    state.0.shell.held_mods = 0;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(alpha_id, false)));
    state.0.shell.held_mods = 1;
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(gamma_id, false)));
    assert_eq!(state.0.controller.borrow().explorer_selected_paths(), vec!["alpha.rs", "beta.rs", "gamma.rs"]);

    state.0.shell.held_mods = 0;
    assert_eq!(handle_key(&mut state.0, 0x43, 2), Some(true));
    assert_eq!((state.0.shell.w6.explorer_clipboard_count, state.0.shell.w6.explorer_clipboard_cut), (3, false));
    assert_eq!(handle_key(&mut state.0, 0x58, 2), Some(true));
    assert_eq!((state.0.shell.w6.explorer_clipboard_count, state.0.shell.w6.explorer_clipboard_cut), (3, true));
    assert!(super::has_cut_path_mirror_for_test("alpha.rs") && super::has_cut_path_mirror_for_test("beta.rs") && super::has_cut_path_mirror_for_test("gamma.rs"));
    assert_eq!(handle_key(&mut state.0, 0x2E, 0), Some(true));
    assert!(state.0.shell.w6.explorer_trash_confirm.is_some());
    assert!(state.0.shell.notice.as_deref().is_some_and(|n| n.contains('3')));

    let mut session = crate::fixture::create_workbench_runtime(&WorkbenchSettings::default(), HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))), scratch.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.select_explorer_path("alpha.rs".to_owned());
        c.explorer_mut_toggle_select("beta.rs");
    }
    let _ = session.runtime.rebuild_frame();
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let rows = session.controller.borrow_mut().view().explorer_rows;
    let styles: Vec<_> = rows.iter().filter(|r| r.path == "alpha.rs" || r.path == "beta.rs").map(|r| {
        let key = kpui::prelude::NodeKey::from_row(r.key);
        slots.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing slot")).style
    }).collect();
    assert_eq!(styles.len(), 2);
    assert_eq!(styles[0], styles[1]);
}

#[test]
fn clicking_compacted_empty_directory_chain_and_deep_package_compact_cleanly() {
    let scratch = DeepScratch::new("empty-chain", false);
    let mut wb = KodeWorkbench::new(scratch.path()).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut wb);
    wb.collapse_all_directories();
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    let src_id = state.0.paths.borrow_mut().intern("src");
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(src_id, true)));
    settle(&mut state.0.controller.borrow_mut());
    let expanded = state.0.controller.borrow().explorer_projected_rows("");
    let chain = expanded.iter().find(|r| r.path == "src/main/java/ja/agent/observability").unwrap_or_else(|| panic!("missing compacted chain"));
    assert!(chain.expanded);
    let chain_id = state.0.paths.borrow_mut().intern(&chain.path);
    dispatch(&mut state, WorkbenchMsg::ExplorerDrag(encode_row_click(chain_id, true)));
    settle(&mut state.0.controller.borrow_mut());
    assert!(state.0.controller.borrow().explorer_projected_rows("").iter().any(|r| r.path == "src" && !r.expanded));

    let deep_ws = TempWorkspace::new("deep-pkg");
    deep_ws.write("src/main/java/ja/agent/observability/App.java", "class App {}\n");
    let mut wb2 = KodeWorkbench::new(deep_ws.path()).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut wb2);
    let rows = wb2.explorer_projected_rows("");
    let compacted = rows.iter().find(|r| r.path == "src/main/java/ja/agent/observability").unwrap_or_else(|| panic!("missing 6-level row"));
    assert_eq!(compacted.label, "src/main/java/ja/agent/observability");
    assert!(compacted.expanded && rows.iter().any(|r| r.path == "src/main/java/ja/agent/observability/App.java"));
    assert_eq!(explorer_row_tooltip_for_width(280.0, compacted).as_deref(), Some("src/main/java/ja/agent/observability"));
    let (display, full) = super::label::fit_chain_label(&compacted.label, 220.0, |s| s.chars().count() as f32 * 6.8);
    assert_eq!(full, "src / main / java / ja / agent / observability");
    assert!(display.starts_with("src / ") && display.ends_with("observability"));
    assert!(!wb2.toggle_directory(&compacted.path).unwrap_or_else(|e| panic!("{e}")));
    assert!(wb2.explorer_projected_rows("").iter().any(|r| r.path == "src" && !r.expanded));
    assert!(wb2.toggle_directory("src").unwrap_or_else(|e| panic!("{e}")));
    settle(&mut wb2);
    assert!(wb2.explorer_projected_rows("").iter().any(|r| r.path == "src/main/java/ja/agent/observability/App.java"));
}

#[test]
fn drop_target_hover_renders_accent_border_on_valid_folder_and_error_on_descendant() {
    use crate::workbench_app::messages::explorer_drag::{encode_drag_begin, encode_drag_hover, encode_drag_release};
    use crate::workbench_app::theme::UiTheme;
    use kpui::types::VectorCommand;

    let scratch = DeepScratch::new("dnd-highlight", false);
    scratch.ws.mkdir("src/nested");
    scratch.ws.mkdir("dst");
    let mut session = crate::fixture::create_workbench_runtime(&WorkbenchSettings::default(), HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))), scratch.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        settle(&mut c);
        let _ = c.expand_directory("src");
        settle(&mut c);
    }
    let (src_id, nested_id, dst_id) = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut paths = st.0.paths.borrow_mut();
        (paths.intern("src"), paths.intern("src/nested"), paths.intern("dst"))
    };
    let rows = session.controller.borrow().explorer_projected_rows("");
    let dst_key = rows.iter().find(|r| r.path == "dst").unwrap_or_else(|| panic!("dst")).key;
    let nested_key = rows.iter().find(|r| r.path == "src/nested").unwrap_or_else(|| panic!("src/nested")).key;
    let colors = UiTheme::Dark.colors();
    let assert_hl = |s: &crate::fixture::WorkbenchSession<HeadlessHost>, rk: RowKey, color, expect_fill| {
        let k = s.runtime.kernel();
        let hl = k.committed_scope_slots(s.scopes.left).unwrap_or(&[]).iter().find(|sl| sl.key == kpui::prelude::NodeKey::from_row(rk).child(9)).unwrap_or_else(|| panic!("missing hl"));
        let cmds = k.committed_canvas_commands(s.scopes.left, hl).unwrap_or_else(|| panic!("missing cmds"));
        if expect_fill {
            assert!(cmds.iter().any(|c| matches!(c, VectorCommand::FillPolygon { .. })));
        }
        assert!(cmds.iter().any(|c| matches!(c, VectorCommand::StrokePolyline { color: c0, .. } if *c0 == color)));
    };
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert!(!session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]).iter().any(|s| s.key == kpui::prelude::NodeKey::from_row(dst_key).child(9)));
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_begin(src_id))).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_hover(dst_id))).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert_hl(&session, dst_key, colors.accent, true);
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_hover(nested_id))).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert_hl(&session, nested_key, colors.err, false);
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_release())).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    assert!(!session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]).iter().any(|s| s.key == kpui::prelude::NodeKey::from_row(nested_key).child(9) || s.key == kpui::prelude::NodeKey::from_row(dst_key).child(9)));
    assert!(scratch.path().join("src/nested").is_dir());
}

#[test]
fn select_opened_file_and_auto_reveal_sync_deep_compacted_chain_and_invalidate_left() {
    use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
    use crate::workbench_app::regions::RegionMask;

    let scratch = DeepScratch::new("deep-locate", true);
    let deep = "src/main/java/ja/agent/observability/App.java";
    let mut wb = KodeWorkbench::new(scratch.path()).unwrap_or_else(|e| panic!("wb: {e}"));
    settle(&mut wb);
    wb.open_file(deep).unwrap_or_else(|e| panic!("open deep: {e}"));
    wb.collapse_all_directories();
    let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID));
    state.0.shell.activate_panel(PanelId::Project);
    state.0.shell.viewport_height = 420.0;
    state.0.shell.w6.scroll.explorer = 0;
    dispatch(&mut state, WorkbenchMsg::LocateActiveFile);
    settle(&mut state.0.controller.borrow_mut());
    let _ = reconcile_explorer_reveal(&mut state.0);
    let (rows, selected_idx, visible) = {
        let c = state.0.controller.borrow();
        let rows = c.explorer_projected_rows("");
        let idx = c.selected_explorer_row_index("").unwrap_or_else(|| panic!("expected selection"));
        let diff = c.is_diff_toolbar_active();
        let drawer = state.0.shell.drawer_mode_with_diff(state.0.shell.viewport_height, diff);
        (rows, idx, crate::explorer::viewport::visible_rows(c.pane_heights(), state.0.shell.viewport_height, drawer, diff, false).max(1))
    };
    assert_eq!(rows[selected_idx].path, deep);
    assert!(rows.iter().any(|r| r.path == "src/main/java/ja/agent/observability" && r.expanded));
    let scroll = state.0.shell.w6.scroll.explorer;
    assert_eq!(scroll, selected_idx.saturating_sub(visible / 2).min(rows.len().saturating_sub(visible)));
    assert!(selected_idx >= scroll && selected_idx < scroll + visible);

    let settings_path = scratch.path().join("settings.jsonc");
    let mut session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default().with_file_path(settings_path.clone()), HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))), scratch.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("runtime: {e}"));
    settle(&mut session.controller.borrow_mut());
    session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::ExplorerMore)).unwrap_or_else(|e| panic!("{e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let expected_label = crate::workbench_app::i18n::tr("explorer-menu-always-select-opened");
    let overlay_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    assert!(overlay_slots.iter().enumerate().any(|(idx, _)| matches!(session.runtime.kernel().committed_a11y(session.scopes.overlay, idx as u32), Some((SemanticRole::MenuItem, n)) if n == expected_label)));
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_toggle_auto_reveal())).unwrap_or_else(|e| panic!("{e}"));
    let disk = fs::read_to_string(&settings_path).unwrap_or_else(|e| panic!("read settings: {e}"));
    assert!(load_layered_config(&[(ConfigTier5::Global, "settings.jsonc", &disk)]).problems.iter().all(|p| p.severity != ConfigProblemSeverity::Error));
    assert!(SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}")).explorer_auto_reveal);
    let (v_top, v_deep) = {
        let mut c = session.controller.borrow_mut();
        let v_top = c.open_file("aa_00.rs").unwrap_or_else(|e| panic!("{e}")).view_id();
        let v_deep = c.open_file(deep).unwrap_or_else(|e| panic!("{e}")).view_id();
        c.activate_view(v_top).unwrap_or_else(|e| panic!("{e}"));
        c.collapse_all_directories();
        (v_top, v_deep)
    };
    session.dispatch_message(WorkbenchMsg::ActivateTab(v_deep)).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut session.controller.borrow_mut());
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(st.0.shell.active_input, ActiveInput::Editor);
        assert!(!st.0.shell.w6.explorer_tree_focused);
    }
    let rows2 = session.controller.borrow().explorer_projected_rows("");
    assert_eq!(rows2[session.controller.borrow().selected_explorer_row_index("").unwrap_or_else(|| panic!("no sel"))].path, deep);
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_toggle_auto_reveal())).unwrap_or_else(|e| panic!("{e}"));
    assert!(!SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}")).explorer_auto_reveal);
    session.dispatch_message(WorkbenchMsg::ActivateTab(v_top)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(rows2[session.controller.borrow().selected_explorer_row_index("").unwrap_or_else(|| panic!("no sel"))].path, deep);

    let before = ImpactSnapshot::capture(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0);
    {
        let mut c = session.controller.borrow_mut();
        c.select_explorer_path("aa_00.rs".to_owned());
        c.open_file(deep).unwrap_or_else(|e| panic!("{e}"));
    }
    session.dispatch_message(WorkbenchMsg::LocateActiveFile).unwrap_or_else(|e| panic!("{e}"));
    settle(&mut session.controller.borrow_mut());
    let after = ImpactSnapshot::capture(&session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0);
    assert!(diff_impact_snapshots(&before, &after).contains(RegionMask::LEFT));
    let final_rows = session.controller.borrow().explorer_projected_rows("");
    let final_idx = session.controller.borrow().selected_explorer_row_index("").unwrap_or_else(|| panic!("sel"));
    assert!(final_rows[final_idx].path == deep && final_rows[final_idx].selected);
    assert!(final_rows.iter().all(|r| r.path != "aa_00.rs" || !r.selected));
}
