// @author kongweiguang
#![deny(unsafe_code)]

//! Consolidated Search panel tests covering dirty-buffer search/replace, modal navigation,
//! bottom Find window grouped tree, contrast, jump highlight, and dismiss.

use std::fs;
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kpui::kit::contrast_ratio;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, Tx, ValueState, WindowId};

use super::tree::{compute_header_path_budgets, format_group_match_count};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::SearchPanelState;
use crate::search_panel::modal_state::ControllerValidationSnapshot;
use crate::search_panel::replace::ReplaceMatchSpan;
use crate::search_panel::replace::preview::{
    ReplacePreviewOptions, build_modal_row_replace_preview,
};
use crate::test_support::{TempWorkspace, key_down};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::input::esc_double_shift::handle_shift_key_event;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenMode};
use crate::workbench_app::shell_state::{ActiveInput, DockArea, PanelId, SettingsState};
use crate::workbench_app::theme::UiTheme;

fn poll_until_complete(state: &mut WorkbenchState) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        let _ = handle_platform_event(state, &PlatformEvent::WakeRequested);
        if state.controller.borrow().search_state() == SearchPanelState::Complete {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_search_complete(wb: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if wb.search_state() == SearchPanelState::Complete {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn unsaved_dirty_buffer_is_searchable_and_replace_is_undoable() {
    let ws = TempWorkspace::new("dirty-replace");
    ws.write("foo.rs", "fn main() {\n    let saved = 1;\n}\n");
    let root = fs::canonicalize(ws.path()).unwrap_or_else(|_| ws.path().to_path_buf());
    let session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), HeadlessHost::new(Size::new(Px(1280.0), Px(800.0))), &root, WindowId::INVALID).unwrap_or_else(|e| panic!("init: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("foo.rs").unwrap_or_else(|e| panic!("open: {e}"));
        c.place_cursor_at_byte(16, false);
        c.insert_text_at_cursor("let x = UNSAVED_TOKEN_99;\n    ").unwrap_or_else(|e| panic!("insert: {e}"));
        c.search("UNSAVED_TOKEN_99").unwrap_or_else(|e| panic!("search: {e}"));
    }
    poll_until_complete(&mut state);
    {
        let c = session.controller.borrow();
        let hits = c.all_search_hits();
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].line, hits[0].column, hits[0].matched_text.as_str()), (2, 13, "UNSAVED_TOKEN_99"));
    }
    {
        let mut c = session.controller.borrow_mut();
        let targets = c.grouped_replace_targets();
        assert_eq!(targets.len(), 1);
        let ws_gen = c.workspace_gen();
        let (snaps, issues) = c.capture_global_replace_snapshots(ws_gen, targets);
        assert!(issues.is_empty(), "unexpected snapshot issues: {issues:?}");
        assert_eq!(c.execute_confirmed_global_replace_actions(&snaps, "REPLACED_99").0.replaced_matches, 1);
        assert!(c.active_buffer().unwrap_or_else(|| panic!("missing buf")).read_text().unwrap_or_default().contains("REPLACED_99"));
        let _ = c.undo_active().unwrap_or_else(|e| panic!("undo: {e}"));
        assert!(c.active_buffer().unwrap_or_else(|| panic!("missing buf")).read_text().unwrap_or_default().contains("UNSAVED_TOKEN_99"));
    }
    let disk_text = fs::read_to_string(root.join("foo.rs")).unwrap_or_default();
    assert!(!disk_text.contains("UNSAVED_TOKEN_99") && !disk_text.contains("REPLACED_99"));
    let _ = ReplaceMatchSpan { start_byte: 0, end_byte: 1, expected_text: "a".to_owned() };
}

#[test]
fn invalid_regex_clears_hits_surfaces_detail_and_disables_replace() {
    let ws = TempWorkspace::new("regex-err");
    ws.write("lib.rs", "pub fn alpha() {}\npub fn beta() {}\n");
    let root = fs::canonicalize(ws.path()).unwrap_or_else(|_| ws.path().to_path_buf());
    let session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), HeadlessHost::new(Size::new(Px(1280.0), Px(800.0))), &root, WindowId::INVALID).unwrap_or_else(|e| panic!("init: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    session.controller.borrow_mut().search_with_options(kode_core::search::SearchQuery::new("alpha").with_regex(true)).unwrap_or_else(|e| panic!("valid search: {e}"));
    poll_until_complete(&mut state);
    assert_eq!(session.controller.borrow().all_search_hits().len(), 1);
    assert!(session.controller.borrow_mut().search_with_options(kode_core::search::SearchQuery::new("[unclosed").with_regex(true)).is_err());

    let (msg, stale, repl_ok, hit_count, search_state) = {
        let c = session.controller.borrow();
        let (e, s, r) = c.search_validation_state();
        (e.map(str::to_owned).unwrap_or_default(), s, r, c.all_search_hits().len(), c.search_state())
    };
    assert!(msg.contains("unclosed character class"), "got: {msg}");
    assert_eq!(hit_count, 0);
    assert_ne!(search_state, SearchPanelState::Searching);
    assert!(!stale && !repl_ok);
    state.shell.w6.search_view.modal.sync_controller_validation(ControllerValidationSnapshot {
        regex_error: Some(&msg),
        results_stale: stale,
        replace_enabled: repl_ok,
    });
    assert!(!state.shell.w6.search_view.modal.can_replace_all(0));
}

#[test]
fn find_modal_keyboard_nav_ctrl_shift_h_replace_preview_and_double_shift_all() {
    let ws = TempWorkspace::new("modal-all");
    ws.write("format_mod.rs", "pub fn format_one() {}\npub fn format_two() {}\npub fn format_three() {}\npub fn format_four() {}\n");
    let root = fs::canonicalize(ws.path()).unwrap_or_else(|_| ws.path().to_path_buf());
    let session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))), &root, WindowId::INVALID).unwrap_or_else(|e| panic!("init: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);

    assert!(handle_platform_event(&mut state, &key_down(0x48, 0x0003)));
    assert!(state.shell.w6.find_in_files_open && state.shell.w6.find_in_files_replace);
    session.controller.borrow_mut().search("format_").unwrap_or_else(|e| panic!("search: {e}"));
    poll_until_complete(&mut state);
    for _ in 0..3 {
        assert!(handle_platform_event(&mut state, &key_down(0x28, 0)));
    }
    assert_eq!(state.shell.w6.search_view.modal.selected_index, 3);
    assert_eq!(state.shell.w6.search_view.modal.preview_context.as_ref().unwrap_or_else(|| panic!("preview")).target_line, 4);

    let rp = build_modal_row_replace_preview(r"fn (\w+)", "pub fn $1_v2", "fn format_four", ReplacePreviewOptions { case_sensitive: true, is_regex: true, preserve_case: false });
    assert_eq!(rp.new_text, "pub fn format_four_v2");

    session.controller.borrow_mut().open_search_results_in_editor_tab("format_").unwrap_or_else(|e| panic!("open tab: {e}"));
    assert!(session.controller.borrow().active_buffer().map(|b| b.read_text().unwrap_or_default()).unwrap_or_default().contains(".kode-search"));
    assert!(handle_platform_event(&mut state, &key_down(0x0D, 0)));
    assert!(!state.shell.w6.find_in_files_open && session.controller.borrow().cursor_line_1based() == 4);

    let _ = handle_shift_key_event(&mut state, 0xA0, true, 100);
    let _ = handle_shift_key_event(&mut state, 0xA0, false, 150);
    let _ = handle_shift_key_event(&mut state, 0xA0, true, 220);
    assert!(handle_shift_key_event(&mut state, 0xA0, false, 270));
    assert!(state.shell.w6.quick_open.open && state.shell.w6.quick_open.mode() == QuickOpenMode::All);
    state.shell.w6.quick_open.push_text("format");
    assert!(state.shell.w6.quick_open.items.iter().any(|i| matches!(i.kind, QuickOpenItemKind::Command { .. }) && i.title.to_ascii_lowercase().contains("format")));
}

#[test]
fn match_count_badge_contrast_passes_wcag_aa_in_dark_and_light_themes() {
    assert_eq!((format_group_match_count(1), format_group_match_count(3)), ("1 match".to_owned(), "3 matches".to_owned()));
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        assert!(contrast_ratio(colors.text_body, colors.active_row) >= 4.5);
    }
    let (narrow_base, narrow_parent) = compute_header_path_budgets(260.0, 13);
    let (wide_base, wide_parent) = compute_header_path_budgets(1440.0, 13);
    assert!(wide_base > narrow_base && wide_parent > narrow_parent && wide_base + wide_parent >= 90);
}

#[test]
fn bottom_find_window_emits_icons_badges_expand_collapse_a11y_and_inline_summary() {
    let ws = TempWorkspace::new("bottom-emit");
    ws.write("apps/kode/src/deep/module/finder.rs", "fn one() { let needle_s = 1; }\nfn two() { let needle_s = 2; }\nfn three() { let needle_s = 3; }\n");
    ws.write("other.rs", "pub const X: &str = \"needle_s\";\n");
    let mut session = create_workbench_runtime_with_settings(&WorkbenchSettings::new(), SettingsState::default(), HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))), ws.path(), WindowId::INVALID).unwrap_or_else(|e| panic!("runtime: {e}"));
    session.controller.borrow_mut().search("needle_s").unwrap_or_else(|e| panic!("search: {e}"));
    wait_search_complete(&mut session.controller.borrow_mut());
    session.dispatch_message(WorkbenchMsg::MovePanel(PanelId::Search, DockArea::Bottom)).unwrap_or_else(|e| panic!("move to bottom: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let root = make_key("kode/search");
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or_else(|| panic!("missing bottom slots"));
    let a11y: Vec<(SemanticRole, String)> = slots.iter().enumerate().filter_map(|(i, _)| session.runtime.kernel().committed_a11y(session.scopes.bottom, i as u32).map(|(r, n)| (r, n.to_owned()))).collect();
    for expected in ["Collapse All", "Expand All", "Exclude file", "Exclude match"] {
        assert!(a11y.iter().any(|(r, n)| *r == SemanticRole::Button && n == expected));
    }
    let summary = session.runtime.kernel().committed_text(session.scopes.bottom, slots.iter().find(|s| s.key == root.child(60)).unwrap_or_else(|| panic!("summary"))).unwrap_or_default();
    assert!(summary.contains("4 matches") || summary.contains('4'));
    let first_header = root.child(0x1000_0000);
    let badge = session.runtime.kernel().committed_text(session.scopes.bottom, slots.iter().find(|s| s.key == first_header.child(7)).unwrap_or_else(|| panic!("badge"))).unwrap_or_default();
    assert!(badge == "3 matches" || badge == "1 match");
    assert!(slots.iter().any(|s| s.key == first_header.child(2)));

    session.dispatch_message(WorkbenchMsg::SearchCollapseAll).unwrap_or_else(|e| panic!("collapse: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild collapsed: {e}"));
    assert!(!session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or(&[]).iter().any(|s| s.key == root.child(0x2000_0000)));
    session.dispatch_message(WorkbenchMsg::SearchExpandAll).unwrap_or_else(|e| panic!("expand: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild expanded: {e}"));
    assert!(session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or(&[]).iter().any(|s| s.key == root.child(0x2000_0000)));
}

#[test]
fn open_location_highlights_search_match_span_and_dismiss_excludes_hit() {
    let ws = TempWorkspace::new("jump-dismiss");
    ws.write("apps/kode/src/deep/module/finder.rs", "fn one() { let needle_j = 1; }\n");
    let wb = KodeWorkbench::new(ws.path()).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = ValueState(WorkbenchState::new(std::rc::Rc::new(std::cell::RefCell::new(wb)), WindowId::INVALID));
    state.0.controller.borrow_mut().search("needle_j").unwrap_or_else(|e| panic!("search: {e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());
    let first = state.0.controller.borrow().all_search_hits()[0].clone();
    let loc_id = state.0.paths.borrow_mut().intern_location(&first.path, first.line, first.column);
    reduce_workbench(&mut state, WorkbenchMsg::OpenLocation(loc_id), &mut Tx::new()).unwrap_or_else(|e| panic!("open loc: {e:?}"));
    assert_eq!(state.0.controller.borrow().active_selected_text().unwrap_or_default(), "needle_j");

    state.0.shell.activate_panel(PanelId::Search);
    state.0.shell.active_input = ActiveInput::Search;
    state.0.shell.w6.search_view.modal.selected_index = 0;
    let before = state.0.shell.w6.search_view.visible_hit_count(state.0.controller.borrow().all_search_hits());
    assert!(handle_platform_event(&mut state.0, &key_down(0x2E, 1)));
    assert_eq!(state.0.shell.w6.search_view.visible_hit_count(state.0.controller.borrow().all_search_hits()) + 1, before);
    assert!(state.0.shell.w6.search_view.is_hit_dismissed(&first.path, first.line, first.column));
}
