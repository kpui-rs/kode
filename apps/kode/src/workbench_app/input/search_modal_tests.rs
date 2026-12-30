// @author kongweiguang
#![deny(unsafe_code)]

//! Integration tests for floating Find in Files modal routing, dismissed-hit SSOT, history, and F3 stepping.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kpui::platform::PlatformEvent;
use kpui::types::WindowId;

use crate::search_panel::modal_state::SearchModalField;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::input::routing::handle_platform_input;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

fn wait_for_search(state: &mut WorkbenchState) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            let _ = c.poll_async_services();
            if c.search_hit_count() > 0 {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ctrl_shift_f_keeps_left_dock_and_routes_query_typing_backspace_and_enter() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w9-find-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("alpha.rs"), "pub fn alpha_finder() {}\n").unwrap();

    let controller = Rc::new(RefCell::new(KodeWorkbench::new(&dir).unwrap()));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state.shell.left.open = true;
    state.shell.left.active = PanelId::Project;

    // Open Find in Files via Ctrl+Shift+F (left dock must remain on Project).
    handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x46,
            pressed: true,
            modifiers: 0x0003,
        },
    );
    assert!(state.shell.w6.find_in_files_open);
    assert!(!state.shell.w6.find_in_files_replace);
    assert!(state.shell.left.open);
    assert_eq!(state.shell.left.active, PanelId::Project);
    assert_eq!(
        state.shell.w6.search_view.modal.focused_field,
        SearchModalField::Query
    );

    // Typing immediately enters the modal query buffer and finds matches.
    handle_platform_input(
        &mut state,
        &PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "alpha_finder".to_owned(),
            from_ime: false,
        },
    );
    assert_eq!(state.shell.search_query, "alpha_finder");
    assert_eq!(state.shell.w6.search_view.modal.query_input.text(), "alpha_finder");
    wait_for_search(&mut state);
    assert!(
        state.controller.borrow().search_hit_count() >= 1,
        "expected live search match for alpha_finder"
    );

    // Backspace edits the modal query buffer even with the left Search dock closed.
    handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x08,
            pressed: true,
            modifiers: 0,
        },
    );
    assert_eq!(state.shell.search_query, "alpha_finde");
    assert_eq!(state.shell.w6.search_view.modal.query_input.text(), "alpha_finde");
    wait_for_search(&mut state);
    assert!(state.controller.borrow().search_hit_count() >= 1);

    // Command::SearchFocusQuery round-trips cleanly without colliding with FocusSearch.
    let focus_cmd = crate::workbench_app::messages::Command::SearchFocusQuery;
    assert_eq!(
        crate::workbench_app::messages::Command::decode(focus_cmd.raw()),
        WorkbenchMsg::SearchFocusQuery
    );
    assert_eq!(state.shell.left.active, PanelId::Project);

    // Pressing Enter opens the matched file at line 1 and closes the modal.
    handle_platform_input(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x0D,
            pressed: true,
            modifiers: 0,
        },
    );
    assert!(!state.shell.w6.find_in_files_open);
    assert_eq!(state.shell.active_input, ActiveInput::Editor);
    assert_eq!(state.controller.borrow().active_relative_path(), "alpha.rs");
    assert_eq!(state.controller.borrow().cursor_line_1based(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dismissed_hit_aligns_modal_preview_enter_jump_and_f3_stepping() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w26-modal-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("targets.rs"),
        "let first = needle_tok;\nlet second = needle_tok;\nlet third = needle_tok;\n",
    )
    .unwrap();

    let controller = Rc::new(RefCell::new(KodeWorkbench::new(&dir).unwrap()));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state.shell.w6.find_in_files_open = true;
    state.shell.search_query = "needle_tok".to_owned();
    crate::workbench_app::input::restart_search(&mut state);
    wait_for_search(&mut state);

    let hits = state.controller.borrow().all_search_hits().to_vec();
    assert!(hits.len() >= 3, "expected 3 hits, got {}", hits.len());
    // Dismiss the first hit; index 0 in the visible list must now target line 2.
    state
        .shell
        .w6
        .search_view
        .dismiss_hit(&hits[0].path, hits[0].line, hits[0].column);
    state.shell.w6.search_view.modal.selected_index = 0;
    super::sync_modal_preview_context(&mut state);
    let ctx = state
        .shell
        .w6
        .search_view
        .modal
        .preview_context
        .as_ref()
        .expect("preview context");
    assert_eq!(ctx.target_line, hits[1].line);

    // F3 in Search dock steps to the next visible hit (index 1 -> line 3), wrapping to line 2.
    state.shell.w6.find_in_files_open = false;
    state.shell.active_input = ActiveInput::Search;
    assert!(super::handle_search_dock_key(&mut state, 0x72, 0).unwrap_or(false));
    assert_eq!(state.controller.borrow().cursor_line_1based(), hits[2].line as usize);
    // Shift+F3 steps back to line 2 (skipping dismissed line 1).
    assert!(super::handle_search_dock_key(&mut state, 0x72, 1).unwrap_or(false));
    assert_eq!(state.controller.borrow().cursor_line_1based(), hits[1].line as usize);

    // Reopen modal and press Enter at selected_index=0 -> jumps to line 2, not dismissed line 1.
    state.shell.w6.find_in_files_open = true;
    state.shell.w6.search_view.modal.selected_index = 0;
    super::handle_find_in_files_modal_key(&mut state, 0x0D, 0);
    assert_eq!(state.controller.borrow().cursor_line_1based(), hits[1].line as usize);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn search_query_history_dedupes_preserves_draft_and_cycles_in_dock() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w26-hist-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.rs"), "fn alpha() {} fn beta() {}\n").unwrap();

    let controller = Rc::new(RefCell::new(KodeWorkbench::new(&dir).unwrap()));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state.shell.active_input = ActiveInput::Search;
    let hist = &mut state.shell.w6.search_view.modal.history;
    hist.push("alpha");
    hist.push("   ");
    hist.push("beta");
    hist.push("alpha");
    assert_eq!(hist.entries(), &["alpha".to_owned(), "beta".to_owned()]);

    state.shell.search_query = "draft_q".to_owned();
    assert!(super::handle_search_dock_key(&mut state, 0x26, 0).unwrap_or(false));
    assert_eq!(state.shell.search_query, "alpha");
    assert!(super::handle_search_dock_key(&mut state, 0x26, 0).unwrap_or(false));
    assert_eq!(state.shell.search_query, "beta");
    assert!(super::handle_search_dock_key(&mut state, 0x28, 0).unwrap_or(false));
    assert_eq!(state.shell.search_query, "alpha");
    assert!(super::handle_search_dock_key(&mut state, 0x28, 0).unwrap_or(false));
    assert_eq!(state.shell.search_query, "draft_q");
    let _ = std::fs::remove_dir_all(&dir);
}
