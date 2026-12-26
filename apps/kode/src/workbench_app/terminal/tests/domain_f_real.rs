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
