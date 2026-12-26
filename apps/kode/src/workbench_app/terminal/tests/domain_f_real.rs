// @author kongweiguang
#![deny(unsafe_code)]

//! Real-environment Wave P7-2B tests (`WP-P7-2B-TERM-REAL`): live ConPTY dual split panes,
//! strict 2-col CJK monospace coordinates, interactive find query editing, and shell profiles.

use std::time::{Duration, Instant};

use kode_terminal::driver::TerminalTransport;

use super::super::TerminalSlot;
use super::super::layout_state::SplitAxis;
use super::super::selection::terminal_col_x_px;

#[test]
fn terminal_strict_two_col_cjk_x_coordinates_align_exactly() {
    let cell_w = 8.25_f32;
    let mixed = "ab\u{4F60}\u{597D}cd";
    let c_offset = mixed.find('c').unwrap_or(0);
    let x_c = terminal_col_x_px(mixed, c_offset, cell_w);
    assert!(
        (x_c - 6.0 * cell_w).abs() < 0.001,
        "expected 'c' at 6.0 * cell_w ({}), got {x_c}",
        6.0 * cell_w
    );
    let ten_ascii = "1234567890";
    let ten_mixed = "\u{4F60}\u{597D}\u{4E16}\u{754C}ab";
    let w_ascii = terminal_col_x_px(ten_ascii, ten_ascii.len(), cell_w);
    let w_mixed = terminal_col_x_px(ten_mixed, ten_mixed.len(), cell_w);
    assert!(
        (w_ascii - w_mixed).abs() < 0.001,
        "expected equal 10-col width: ascii={w_ascii} mixed={w_mixed}"
    );
}

#[test]
fn interactive_find_query_edits_and_profile_picker_state_work_cleanly() {
    let mut slot = TerminalSlot::new();
    let _id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("loopback open failed: {e}"));
    slot.open_find_with_query(String::new());
    assert!(slot.is_find_open());
    slot.append_find_query("ab");
    slot.append_find_query("c\n");
    assert_eq!(slot.screen_view(8).find_query, "abc");
    slot.pop_find_query();
    assert_eq!(slot.screen_view(8).find_query, "ab");
    slot.close_find();
    assert!(!slot.is_find_open());

    assert!(!slot.screen_view(8).profile_menu_open);
    slot.toggle_profile_menu();
    let view = slot.screen_view(8);
    assert!(view.profile_menu_open);
    assert!(!view.available_profiles.is_empty());
    slot.toggle_profile_menu();
    assert!(!slot.screen_view(8).profile_menu_open);
}

#[test]
fn terminal_ctrl_f_and_find_bar_route_open_find_cleanly() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use kpui::platform::PlatformEvent;
    use kpui::prelude::WindowId;

    use crate::workbench_app::KodeWorkbench;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};

    let controller = KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
        .unwrap_or_else(|e| panic!("controller init failed: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
    state.shell.bottom.open = true;
    state.shell.bottom.active = PanelId::Terminal;
    state.shell.active_input = ActiveInput::Terminal;
    // Ctrl+F (mod=2) must open the terminal find bar even via non-ctx handle_platform_event.
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x46,
            pressed: true,
            modifiers: 2,
        },
    ));
    let opened = state.controller.borrow().terminal_slot().is_find_open();
    assert!(opened);
    state.controller.borrow_mut().terminal_slot_mut().close_find();
    // Ctrl+Shift+F (mod=3) opens terminal find bar as well.
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x46,
            pressed: true,
            modifiers: 3,
        },
    ));
    assert!(state.controller.borrow().terminal_slot().is_find_open());
}

#[test]
fn terminal_link_jump_resolves_workspace_src_lib_rs_line_and_col() {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};

    use super::super::links::ResolvedLinkAction;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("kode_term_jump_{}_{nanos}", std::process::id()));
    let src = root.join("src");
    fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    fs::write(src.join("lib.rs"), b"pub fn a() {}\npub fn b() {}\npub fn c() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));

    let mut slot = TerminalSlot::new();
    slot.set_workspace_root(Some(root.clone()), 1);
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let text = "error at src/lib.rs:3:1";
    let mut cells = vec![TermCell::BLANK; 40];
    for (idx, ch) in text.chars().enumerate() {
        cells[idx] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
    }
    let mut delta = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 40, 4),
    )
    .with_full_repaint(true);
    assert!(delta.push_dirty_row(0, &cells));
    if let Some(mirror) = slot.mirrors.get_mut(&id) {
        assert!(mirror.apply_delta(&delta));
    }

    let hit_byte = text.find("src/lib.rs").unwrap_or(0) + 4;
    let action = slot.resolve_link_at(0, hit_byte, 4);
    assert_eq!(
        action,
        Some(ResolvedLinkAction::OpenFile {
            relative_path: "src/lib.rs".to_string(),
            line: 3,
            col: 1,
        })
    );
    let _ = fs::remove_dir_all(&root);
}

#[cfg(windows)]
#[test]
fn real_conpty_split_panes_isolate_output_and_close_without_orphans() {
    let mut slot = TerminalSlot::new();
    let pane_a = slot
        .open(TerminalTransport::ConPty {
            command: "cmd.exe /d /q".to_string(),
        })
        .unwrap_or_else(|e| panic!("spawn real ConPTY pane A failed: {e}"));
    let pane_b = slot
        .split_active_with_transport(
            SplitAxis::Vertical,
            TerminalTransport::ConPty {
                command: "cmd.exe /d /q".to_string(),
            },
        )
        .unwrap_or_else(|e| panic!("spawn real ConPTY split pane B failed: {e}"));
    assert_ne!(pane_a, pane_b);
    assert_eq!(slot.open_count(), 2);

    let ready_deadline = Instant::now() + Duration::from_secs(6);
    let (mut wrote_a, mut wrote_b) = (false, false);
    while Instant::now() < ready_deadline && !(wrote_a && wrote_b) {
        let _ = slot.poll_deltas();
        if !wrote_a && slot.switch_session(pane_a) {
            wrote_a = slot.write_active_bytes(b"echo KODE_REAL_PANE_A\r\n").is_ok();
        }
        if !wrote_b && slot.switch_session(pane_b) {
            wrote_b = slot.write_active_bytes(b"echo KODE_REAL_PANE_B\r\n").is_ok();
        }
        if !(wrote_a && wrote_b) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert!(wrote_a && wrote_b, "expected both real ConPTY panes to start and accept input");

    let deadline = Instant::now() + Duration::from_secs(6);
    let mut both_ready = false;
    while Instant::now() < deadline {
        let _ = slot.poll_deltas();
        let view = slot.screen_view(24);
        if view.split_panes.len() == 2 {
            let a_ok = view.split_panes[0]
                .lines
                .iter()
                .any(|l| l.contains("KODE_REAL_PANE_A"));
            let b_ok = view.split_panes[1]
                .lines
                .iter()
                .any(|l| l.contains("KODE_REAL_PANE_B"));
            if a_ok && b_ok {
                both_ready = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(both_ready, "expected both real ConPTY split panes to echo independently");
    let view = slot.screen_view(24);
    assert!(!view.split_panes[0].lines.iter().any(|l| l.contains("KODE_REAL_PANE_B")));
    assert!(!view.split_panes[1].lines.iter().any(|l| l.contains("KODE_REAL_PANE_A")));

    // Closing pane B leaves pane A live and collapses split tree cleanly.
    assert!(slot.switch_session(pane_b));
    assert!(slot.close_active());
    assert_eq!(slot.open_count(), 1);
    assert_eq!(slot.active_session_raw(), Some(pane_a.raw()));
    assert!(slot.close_active());
    assert_eq!(slot.open_count(), 0);
}
