// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end DD-13 acceptance tests covering dirty-buffer global search, Find/Replace in Files
//! modal navigation & regex preview, controller regex diagnostics, and Search Everywhere `All`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::modal_state::ControllerValidationSnapshot;
use crate::search_panel::replace::ReplaceMatchSpan;
use crate::search_panel::replace::preview::{
    ReplacePreviewOptions, build_modal_row_replace_preview,
};
use crate::search_panel::SearchPanelState;
use crate::workbench_app::input::esc_double_shift::handle_shift_key_event;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::quick_open::{QuickOpenItemKind, QuickOpenMode};
use crate::workbench_app::shell_state::SettingsState;

static DD13_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempWs(PathBuf);

impl TempWs {
    fn new(label: &str) -> Self {
        let seq = DD13_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-dd13-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(fs::canonicalize(&dir).unwrap_or(dir))
    }

    fn write(&self, rel: &str, body: &str) {
        let full = self.0.join(rel);
        if let Some(p) = full.parent() {
            fs::create_dir_all(p).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        fs::write(&full, body).unwrap_or_else(|e| panic!("write: {e}"));
    }
}

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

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

#[test]
fn unsaved_dirty_buffer_is_searchable_and_replace_is_undoable() {
    let ws = TempWs::new("dirty-replace");
    ws.write("foo.rs", "fn main() {\n    let saved = 1;\n}\n");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(800.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);

    {
        let mut c = session.controller.borrow_mut();
        c.open_file("foo.rs").unwrap_or_else(|e| panic!("open: {e}"));
        c.place_cursor_at_byte(16, false);
        c.insert_text_at_cursor("let x = UNSAVED_TOKEN_99;\n    ")
            .unwrap_or_else(|e| panic!("insert: {e}"));
        c.search("UNSAVED_TOKEN_99")
            .unwrap_or_else(|e| panic!("search: {e}"));
    }
    poll_until_complete(&mut state);

    let (hits_len, hit_line, hit_col, hit_matched) = {
        let c = session.controller.borrow();
        let hits = c.all_search_hits();
        assert_eq!(hits.len(), 1, "unsaved token must be found by global search");
        (hits.len(), hits[0].line, hits[0].column, hits[0].matched_text.clone())
    };
    assert_eq!(hits_len, 1);
    assert_eq!(hit_line, 2);
    assert_eq!(hit_col, 13);
    assert_eq!(hit_matched, "UNSAVED_TOKEN_99");

    // Replace dirty buffer occurrence and verify single-step undo restores unsaved edit.
    {
        let mut c = session.controller.borrow_mut();
        let targets = c.grouped_replace_targets();
        assert_eq!(targets.len(), 1);
        let ws_gen = c.workspace_gen();
        let (snaps, issues) = c.capture_global_replace_snapshots(ws_gen, targets);
        assert!(issues.is_empty(), "unexpected snapshot issues: {issues:?}");
        let (report, _) = c.execute_confirmed_global_replace_actions(&snaps, "REPLACED_99");
        assert_eq!(report.replaced_matches, 1);
        let text_after = c
            .active_buffer()
            .unwrap_or_else(|| panic!("missing buf"))
            .read_text()
            .unwrap_or_default();
        assert!(text_after.contains("REPLACED_99"));
        let _ = c.undo_active().unwrap_or_else(|e| panic!("undo: {e}"));
        let text_undone = c
            .active_buffer()
            .unwrap_or_else(|| panic!("missing buf"))
            .read_text()
            .unwrap_or_default();
        assert!(text_undone.contains("UNSAVED_TOKEN_99"));
    }
    // Verify disk file remained untouched throughout.
    let disk_text = fs::read_to_string(ws.0.join("foo.rs")).unwrap_or_default();
    assert!(!disk_text.contains("UNSAVED_TOKEN_99"));
    assert!(!disk_text.contains("REPLACED_99"));
    let _ = ReplaceMatchSpan {
        start_byte: 0,
        end_byte: 1,
        expected_text: "a".to_owned(),
    };
}

#[test]
fn invalid_regex_clears_hits_surfaces_detail_and_disables_replace() {
    let ws = TempWs::new("regex-err");
    ws.write("lib.rs", "pub fn alpha() {}\npub fn beta() {}\n");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(800.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);

    {
        let mut c = session.controller.borrow_mut();
        c.search_with_options(kode_core::search::SearchQuery::new("alpha").with_regex(true))
            .unwrap_or_else(|e| panic!("valid search: {e}"));
    }
    poll_until_complete(&mut state);
    assert_eq!(session.controller.borrow().all_search_hits().len(), 1);

    let err = session
        .controller
        .borrow_mut()
        .search_with_options(kode_core::search::SearchQuery::new("[unclosed").with_regex(true));
    assert!(err.is_err());

    let (rx_err, stale, repl_ok, hit_count, search_state) = {
        let c = session.controller.borrow();
        let (e, s, r) = c.search_validation_state();
        (e.map(str::to_owned), s, r, c.all_search_hits().len(), c.search_state())
    };
    let msg = rx_err.unwrap_or_default();
    assert!(msg.contains("unclosed character class"), "got: {msg}");
    assert_eq!(hit_count, 0, "stale hits must be cleared on invalid regex");
    assert_ne!(search_state, SearchPanelState::Searching);
    assert!(!stale, "results_stale must be false after clearing stale hits");
    assert!(!repl_ok, "replace must be disabled on invalid regex");

    state
        .shell
        .w6
        .search_view
        .modal
        .sync_controller_validation(ControllerValidationSnapshot {
            regex_error: Some(&msg),
            results_stale: stale,
            replace_enabled: repl_ok,
        });
    assert!(!state.shell.w6.search_view.modal.can_replace_all(0));
}

#[test]
fn find_modal_keyboard_nav_ctrl_shift_h_replace_preview_and_double_shift_all() {
    let ws = TempWs::new("modal-all");
    ws.write(
        "format_mod.rs",
        "pub fn format_one() {}\npub fn format_two() {}\npub fn format_three() {}\npub fn format_four() {}\n",
    );
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(800.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);

    // Ctrl+Shift+H opens Find/Replace in Files in replace mode.
    let ctrl_shift_h = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x48,
        pressed: true,
        modifiers: 0x0003,
    };
    assert!(handle_platform_event(&mut state, &ctrl_shift_h));
    assert!(state.shell.w6.find_in_files_open);
    assert!(state.shell.w6.find_in_files_replace);

    // Populate search hits and navigate Down x3 -> 4th hit (index 3) -> Enter jumps to line 4.
    session
        .controller
        .borrow_mut()
        .search("format_")
        .unwrap_or_else(|e| panic!("search: {e}"));
    poll_until_complete(&mut state);
    for _ in 0..3 {
        let down = PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x28,
            pressed: true,
            modifiers: 0,
        };
        assert!(handle_platform_event(&mut state, &down));
    }
    assert_eq!(state.shell.w6.search_view.modal.selected_index, 3);
    let preview = state
        .shell
        .w6
        .search_view
        .modal
        .preview_context
        .as_ref()
        .unwrap_or_else(|| panic!("expected preview context"));
    assert_eq!(preview.target_line, 4);

    // Verify regex capture-group replace preview ($1).
    let rp = build_modal_row_replace_preview(
        r"fn (\w+)",
        "pub fn $1_v2",
        "fn format_four",
        ReplacePreviewOptions {
            case_sensitive: true,
            is_regex: true,
            preserve_case: false,
        },
    );
    assert_eq!(rp.new_text, "pub fn format_four_v2");

    // Verify Open in Editor Tab creates a real .kode-search tab.
    verify_open_tab_and_double_shift_all(&mut state, &session.controller);
}

fn verify_open_tab_and_double_shift_all(
    state: &mut WorkbenchState,
    controller: &std::rc::Rc<std::cell::RefCell<crate::workbench_app::controller::KodeWorkbench>>,
) {
    controller
        .borrow_mut()
        .open_search_results_in_editor_tab("format_")
        .unwrap_or_else(|e| panic!("open tab: {e}"));
    let tab_body = controller
        .borrow()
        .active_buffer()
        .map(|b| b.read_text().unwrap_or_default())
        .unwrap_or_default();
    assert!(tab_body.contains(".kode-search"), "got tab body: {tab_body}");

    // Press Enter on the modal selection to jump to line 4 of format_mod.rs.
    let enter = PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: 0x0D,
        pressed: true,
        modifiers: 0,
    };
    assert!(handle_platform_event(state, &enter));
    assert!(!state.shell.w6.find_in_files_open);
    assert_eq!(controller.borrow().cursor_line_1based(), 4);

    // Double-Shift opens true Search Everywhere (QuickOpenMode::All).
    let _ = handle_shift_key_event(state, 0xA0, true, 100);
    let _ = handle_shift_key_event(state, 0xA0, false, 150);
    let _ = handle_shift_key_event(state, 0xA0, true, 220);
    assert!(handle_shift_key_event(state, 0xA0, false, 270));
    assert!(state.shell.w6.quick_open.open);
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::All);
    state.shell.w6.quick_open.push_text("format");
    assert!(
        state
            .shell
            .w6
            .quick_open
            .items
            .iter()
            .any(|i| matches!(i.kind, QuickOpenItemKind::Command { .. })
                && i.title.to_ascii_lowercase().contains("format"))
    );
}
