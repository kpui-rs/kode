// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for authoritative ConPTY scrollback retention and `Ctrl+F` search.

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{TermGrid, TerminalRevision, VtParser};

use super::super::TerminalSlot;

fn seed_30_line_burst(slot: &mut TerminalSlot) -> (kode_terminal::TerminalSessionId, TermGrid, VtParser, TerminalRevision) {
    let mut grid = TermGrid::new(100, 9);
    let mut parser = VtParser::new();
    slot.resize_active(100, 9);
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open loopback failed: {e}"));

    parser.feed_ascii(b"\x1b[2J\x1b[HPS C:\\repo> ", &mut grid);
    let d0 = grid
        .take_delta(TerminalRevision::INITIAL)
        .unwrap_or_else(|| panic!("expected initial delta"));
    assert!(slot.apply_mirror_delta_for_test(id, true, &d0));

    let mut stream = String::from("\r\n");
    for i in 1..=30 {
        if i == 3 || i == 18 || i == 29 {
            stream.push_str(&format!("LINE {i} NEEDLE_TOKEN\r\n"));
        } else {
            stream.push_str(&format!("LINE {i}\r\n"));
        }
    }
    parser.feed_ascii(stream.as_bytes(), &mut grid);
    assert!(grid.scrollback_len() >= 20);
    let d1 = grid
        .take_delta(d0.target_revision())
        .unwrap_or_else(|| panic!("expected burst delta"));
    assert!(slot.apply_mirror_delta_for_test(id, true, &d1));
    (id, grid, parser, d1.target_revision())
}

#[test]
fn burst_30_lines_in_9_row_viewport_retains_scrollback_and_finds_all_3_matches() {
    let mut slot = TerminalSlot::new();
    let _ = seed_30_line_burst(&mut slot);

    let sb_len = slot.active_mirror().map_or(0, |m| m.scrollback_len());
    assert!(sb_len >= 20, "expected >= 20 scrollback rows, got {sb_len}");

    // Search NEEDLE_TOKEN across scrollback + screen.
    slot.open_find_with_query("NEEDLE_TOKEN".to_string());
    let view_0 = slot.screen_view(9);
    assert_eq!(view_0.find_match_label, "1/3");
    assert!(view_0.lines.iter().any(|l| l.contains("LINE 3 NEEDLE_TOKEN")));

    // Next Match -> LINE 18 -> LINE 29.
    let _ = slot.find_next_match().unwrap_or_else(|| panic!("match 2/3"));
    let view_1 = slot.screen_view(9);
    assert_eq!(view_1.find_match_label, "2/3");
    assert!(view_1.lines.iter().any(|l| l.contains("LINE 18 NEEDLE_TOKEN")));

    let _ = slot.find_next_match().unwrap_or_else(|| panic!("match 3/3"));
    let view_2 = slot.screen_view(9);
    assert_eq!(view_2.find_match_label, "3/3");
    assert!(view_2.lines.iter().any(|l| l.contains("LINE 29 NEEDLE_TOKEN")));

    // Shift+F3 / Previous Match -> LINE 18 -> LINE 3.
    let _ = slot.find_prev_match();
    assert!(slot.screen_view(9).lines.iter().any(|l| l.contains("LINE 18 NEEDLE_TOKEN")));
    let _ = slot.find_prev_match();
    let back_to_3 = slot.screen_view(9);
    assert_eq!(back_to_3.find_match_label, "1/3");
    assert!(back_to_3.lines.iter().any(|l| l.contains("LINE 3 NEEDLE_TOKEN")));
}

#[test]
fn width_resize_preserves_and_csi_3j_clears_mirror_scrollback() {
    let mut slot = TerminalSlot::new();
    let (id, mut grid, mut parser, rev) = seed_30_line_burst(&mut slot);

    grid.resize(80, 9);
    let d2 = grid
        .take_delta(rev)
        .unwrap_or_else(|| panic!("expected resize delta"));
    assert!(slot.apply_mirror_delta_for_test(id, true, &d2));
    assert!(
        slot.active_mirror().map_or(0, |m| m.scrollback_len()) >= 20,
        "width resize must preserve authoritative scrollback in mirror"
    );

    parser.feed_ascii(b"\x1b[3J", &mut grid);
    let d3 = grid
        .take_delta(d2.target_revision())
        .unwrap_or_else(|| panic!("expected CSI 3 J delta"));
    assert!(slot.apply_mirror_delta_for_test(id, true, &d3));
    assert_eq!(slot.active_mirror().map_or(usize::MAX, |m| m.scrollback_len()), 0);
}

#[cfg(windows)]
#[test]
fn real_conpty_pwsh_scrollback_is_searchable_via_ctrl_f() {
    use std::time::{Duration, Instant};

    let mut slot = TerminalSlot::new();
    slot.resize_active(100, 9);
    let _id = slot
        .open(TerminalTransport::ConPty {
            command: "pwsh.exe -NoLogo -NoProfile".to_string(),
        })
        .unwrap_or_else(|e| panic!("spawn pwsh ConPTY failed: {e}"));

    let wait_ready = Instant::now() + Duration::from_secs(6);
    while Instant::now() < wait_ready {
        let _ = slot.poll_deltas();
        if slot
            .active_mirror()
            .is_some_and(|m| m.screen_lines().iter().any(|l| l.contains("PS ")))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let cmd = "$t='NEEDLE'+'_TOKEN'; 1..30 | ForEach-Object { if ($_ -eq 3 -or $_ -eq 18 -or $_ -eq 29) { \"LINE $_ $t\" } else { \"LINE $_\" } }; 'END_'+'DONE'\r\n";
    slot.write_active_bytes(cmd.as_bytes())
        .unwrap_or_else(|e| panic!("write pwsh cmd failed: {e}"));

    let deadline = Instant::now() + Duration::from_secs(8);
    let mut done = false;
    while Instant::now() < deadline {
        let _ = slot.poll_deltas();
        if slot
            .active_mirror()
            .is_some_and(|m| m.screen_lines().iter().any(|l| l.contains("END_DONE")))
        {
            done = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(done, "expected pwsh ConPTY output to reach END_DONE");

    let sb_len = slot.active_mirror().map_or(0, |m| m.scrollback_len());
    assert!(
        sb_len >= 20,
        "expected >= 20 live ConPTY scrollback lines, got {sb_len}"
    );

    slot.open_find_with_query("NEEDLE_TOKEN".to_string());
    let view = slot.screen_view(9);
    assert_eq!(
        view.find_match_label, "1/3",
        "expected 1/3 NEEDLE_TOKEN matches across live ConPTY scrollback, got {}",
        view.find_match_label
    );
    assert!(
        view.lines.iter().any(|l| l.contains("LINE 3 NEEDLE_TOKEN")),
        "expected live ConPTY find to reveal LINE 3 NEEDLE_TOKEN, got {:?}",
        view.lines
    );
    let _ = slot.close_active();
}
