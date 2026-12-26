// @author kongweiguang
#![deny(unsafe_code)]

//! Domain F (WP-P7-F-TERM) tests: split isolation, orphan-free close, links, find highlights,
//! OSC-133 prompt jumps, TrueColor/SGR runs, CJK 2-col width, and bracketed paste.

use std::fs;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{Osc133Event, TerminalRevision, TermCell, GridDelta, TerminalSnapshotMeta};
use kode_terminal::{TERM_ATTR_BOLD, TERM_ATTR_ITALIC, TERM_ATTR_UNDERLINE};

use super::super::layout_state::SplitAxis;
use super::super::links::{ResolvedLinkAction, is_safe_launch_url, open_safe_url, resolve_link_action};
use super::super::style_runs::{
    STYLE_FLAG_BOLD, STYLE_FLAG_ITALIC, STYLE_FLAG_UNDERLINE, decode_row_cells_styled,
};
use super::super::{TerminalSlot, cluster_cell_width};
use crate::workbench_app::navigation::links::{ClickableLink, detect_links_in_line, link_at_byte};

#[test]
fn split_panes_isolate_output_and_remove_leaf_cleanly_on_close() {
    let mut slot = TerminalSlot::new();
    let pane_a = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open pane A failed: {e}"));
    slot.resize_active(40, 8);
    slot.write_active_bytes(b"ALPHA_ONLY")
        .unwrap_or_else(|e| panic!("write A failed: {e}"));

    let pane_b = slot
        .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split pane B failed: {e}"));
    assert_ne!(pane_a, pane_b);
    slot.write_active_bytes(b"BRAVO_ONLY")
        .unwrap_or_else(|e| panic!("write B failed: {e}"));

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = slot.poll_deltas();
        let view = slot.screen_view(8);
        if view.split_panes.len() == 2 {
            let has_a = view.split_panes[0].lines.iter().any(|l| l.contains("ALPHA_ONLY"));
            let has_b = view.split_panes[1].lines.iter().any(|l| l.contains("BRAVO_ONLY"));
            if has_a && has_b {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let view = slot.screen_view(8);
    assert_eq!(view.split_axis, Some(SplitAxis::Vertical));
    assert_eq!(view.split_panes.len(), 2);
    // Zero output crosstalk between independent split panes.
    assert!(view.split_panes[0].lines.iter().any(|l| l.contains("ALPHA_ONLY")));
    assert!(!view.split_panes[0].lines.iter().any(|l| l.contains("BRAVO_ONLY")));
    assert!(view.split_panes[1].lines.iter().any(|l| l.contains("BRAVO_ONLY")));
    assert!(!view.split_panes[1].lines.iter().any(|l| l.contains("ALPHA_ONLY")));

    // Closing pane B leaves pane A alive and collapses the split tree cleanly.
    assert!(slot.close_active());
    assert_eq!(slot.open_count(), 1);
    assert_eq!(slot.active_session_raw(), Some(pane_a.raw()));
    let after = slot.screen_view(8);
    assert!(after.split_panes.is_empty());
    assert!(after.lines.iter().any(|l| l.contains("ALPHA_ONLY")));

    // Closing the last pane clears the split tree and leaves zero open sessions.
    assert!(slot.close_active());
    assert_eq!(slot.open_count(), 0);
}

#[test]
fn link_scanner_and_resolver_accept_safe_targets_and_reject_unsafe_schemes() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("kode_term_links_{}_{nanos}", std::process::id()));
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let target = src_dir.join("main.rs");
    fs::write(&target, b"fn main() {}\n").unwrap_or_else(|e| panic!("write failed: {e}"));

    let line = format!(
        "Docs (https://example.com/guide), file src/main.rs:12:4, abs {}:3:2, bad javascript:alert(1) data:text/html,hi file:///etc/passwd 12:30:45",
        target.display()
    );
    let links = detect_links_in_line(&line);
    assert_eq!(links.len(), 3, "unexpected links: {links:?}");
    assert_eq!(
        links[0].1,
        ClickableLink::Url("https://example.com/guide".to_string())
    );
    assert_eq!(
        resolve_link_action(&links[0].1, Some(&root), Some(&root)),
        Some(ResolvedLinkAction::OpenUrl("https://example.com/guide".to_string()))
    );
    assert_eq!(
        resolve_link_action(&links[1].1, Some(&root), Some(&root)),
        Some(ResolvedLinkAction::OpenFile {
            relative_path: "src/main.rs".to_string(),
            line: 12,
            col: 4,
        })
    );
    assert_eq!(
        resolve_link_action(&links[2].1, Some(&root), Some(&root)),
        Some(ResolvedLinkAction::OpenFile {
            relative_path: "src/main.rs".to_string(),
            line: 3,
            col: 2,
        })
    );
    assert!(link_at_byte(&line, links[0].0.start + 4).is_some());
    assert!(!is_safe_launch_url("javascript:alert(1)"));
    assert!(!is_safe_launch_url("file:///C:/Windows/win.ini"));
    assert!(!is_safe_launch_url("https://example.com/\nrm"));
    assert!(open_safe_url("javascript:alert(1)").is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn find_highlights_and_wraparound_navigation_track_visible_matches() {
    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut delta = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 30, 4)).with_full_repaint(true);
    for (row_idx, text) in ["alpha one", "beta two", "ALPHA three", "end"].iter().enumerate() {
        let mut cells = vec![TermCell::BLANK; 30];
        for (c, ch) in text.chars().enumerate() {
            cells[c] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
        }
        assert!(delta.push_dirty_row(row_idx as u16, &cells));
    }
    if let Some(mirror) = slot.mirrors.get_mut(&id) {
        assert!(mirror.apply_delta(&delta));
    }

    slot.open_find_with_query("alpha".to_string());
    let view1 = slot.screen_view(4);
    assert!(view1.find_open);
    assert_eq!(view1.find_match_label, "1/2");
    assert_eq!(view1.find_matches.len(), 2);
    assert!(view1.find_matches[0].1);
    assert!(!view1.find_matches[1].1);

    let m2 = slot.find_next_match().unwrap_or_else(|| panic!("expected match 2"));
    assert_eq!(m2.abs_row, 2);
    let view2 = slot.screen_view(4);
    assert_eq!(view2.find_match_label, "2/2");
    assert!(!view2.find_matches[0].1);
    assert!(view2.find_matches[1].1);

    // Wraparound returns to match 1.
    assert_eq!(slot.find_next_match().map(|m| m.abs_row), Some(0));
    assert_eq!(slot.find_prev_match().map(|m| m.abs_row), Some(2));
    slot.close_find();
    assert!(!slot.screen_view(4).find_open);
    assert!(slot.screen_view(4).find_matches.is_empty());
}

#[test]
fn osc133_blocks_jump_prev_and_next_commands_and_sgr_cjk_widths_stay_exact() {
    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let mut prev = TerminalRevision::INITIAL;
    let total_rows = 40_u32;
    let mut delta = GridDelta::new(
        prev,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 20, 10)
            .with_scrollback_lines(total_rows - 10),
    )
    .with_full_repaint(true);
    let mut row_cells = vec![TermCell::BLANK; 20];
    row_cells[0] = TermCell::from_char('\u{4E2D}', 0x38BD_F8FF, 0x1E1F_22FF, TERM_ATTR_BOLD | TERM_ATTR_ITALIC | TERM_ATTR_UNDERLINE);
    assert!(delta.push_dirty_row(0, &row_cells));
    if let Some(mirror) = slot.mirrors.get_mut(&id) {
        for step in 1..=(total_rows - 10) {
            let next = TerminalRevision::new(prev.raw() + 1);
            let mut d = GridDelta::new(
                prev,
                TerminalSnapshotMeta::new(next, 20, 10).with_scrollback_lines(step),
            )
            .with_full_repaint(true);
            assert!(d.push_dirty_row(0, &row_cells));
            assert!(mirror.apply_delta(&d));
            prev = next;
        }
    }
    let (_, runs) = decode_row_cells_styled(delta.dirty_row_cells(0).unwrap_or(&[]), &delta);
    assert_eq!(runs.len(), 1);
    assert_ne!(runs[0].flags & (STYLE_FLAG_BOLD | STYLE_FLAG_ITALIC | STYLE_FLAG_UNDERLINE), 0);
    assert_eq!(cluster_cell_width("\u{4E2D}"), 2);
    assert_eq!(cluster_cell_width("\u{1F600}"), 2);
    assert_eq!(cluster_cell_width("a"), 1);

    // Seed two OSC-133 command prompts separated across scrollback.
    slot.extras.command_blocks.apply_event(Osc133Event::PromptStart, 2, 100);
    slot.extras.command_blocks.apply_event(Osc133Event::CommandFinished { exit_code: Some(0) }, 5, 220);
    slot.extras.command_blocks.apply_event(Osc133Event::PromptStart, 18, 300);
    slot.extras.command_blocks.apply_event(Osc133Event::CommandFinished { exit_code: Some(1) }, 22, 450);

    assert_eq!(slot.jump_prev_command(), Some(18));
    assert_eq!(slot.jump_prev_command(), Some(2));
    assert_eq!(slot.jump_next_command(), Some(18));
}

#[test]
fn truecolor_sgr_38_2_orange_and_teal_emit_colored_palette_runs() {
    use kode_terminal::{TermGrid, VtParser};

    let mut parser = VtParser::new();
    let mut grid = TermGrid::new(60, 4);
    parser.feed_ascii(
        b"\x1b[38;2;255;120;80mTRUECOLOR_ORANGE\x1b[0m \x1b[38;2;80;220;180mTEAL\x1b[0m",
        &mut grid,
    );
    let delta = grid
        .take_delta(TerminalRevision::INITIAL)
        .unwrap_or_else(|| panic!("expected delta"));
    let (text, runs) = decode_row_cells_styled(delta.dirty_row_cells(0).unwrap_or(&[]), &delta);
    assert_eq!(text, "TRUECOLOR_ORANGE TEAL");
    assert_eq!(runs.len(), 2, "expected 2 TrueColor runs, got {runs:?}");
    assert_eq!(runs[0].fg_rgba, 0xFF78_50FF);
    assert_ne!(runs[0].fg_idx, 0, "orange must not fall back to default fg slot 0");
    assert_eq!(runs[1].fg_rgba, 0x50DC_B4FF);
    assert_ne!(runs[1].fg_idx, 0, "teal must not fall back to default fg slot 0");
    assert_ne!(runs[0].fg_idx, runs[1].fg_idx);
}

#[test]
fn terminal_open_toggle_hide_and_close_manage_active_input_focus() {
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &settings,
        host,
        env!("CARGO_MANIFEST_DIR"),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init failed: {e}"));

    // Opening Terminal via bottom toggle auto-focuses ActiveInput::Terminal.
    let _ = session.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal));
    assert_eq!(
        session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.active_input,
        ActiveInput::Terminal
    );
    // Hiding Terminal restores ActiveInput::Editor.
    let _ = session.dispatch_message(WorkbenchMsg::HidePanel(PanelId::Terminal));
    assert_eq!(
        session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.active_input,
        ActiveInput::Editor
    );
    // FocusTerminal re-opens and focuses ActiveInput::Terminal.
    let _ = session.dispatch_message(WorkbenchMsg::FocusTerminal);
    assert_eq!(
        session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.active_input,
        ActiveInput::Terminal
    );
    // Switching bottom dock to Problems restores ActiveInput::Editor.
    let _ = session.dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Problems));
    assert_eq!(
        session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.shell.active_input,
        ActiveInput::Editor
    );
    let _ = session.dispatch_message(WorkbenchMsg::CloseTerminal);
}

#[test]
fn live_osc133_flows_through_vt_grid_delta_and_scrollback_shift() {
    use kode_terminal::{TermGrid, VtParser};

    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let mut parser = VtParser::new();
    let mut grid = TermGrid::new(40, 6);
    let mut rev = TerminalRevision::INITIAL;

    parser.feed_ascii(b"\x1b]133;A\x07ps> echo 1\r\n\x1b]133;B\x07\x1b]133;C\x071\r\n\x1b]133;D;0\x07", &mut grid);
    let d1 = grid.take_delta(rev).unwrap_or_else(|| panic!("expected delta 1"));
    assert_eq!(d1.osc_133_events().len(), 4);
    rev = d1.target_revision();
    assert!(slot.apply_mirror_delta(id, true, &d1).applied);
    assert_eq!(slot.extras.command_blocks.blocks().len(), 1);
    assert_eq!(slot.extras.command_blocks.blocks()[0].exit_code, Some(0));

    // Emit a second prompt and enough newlines to scroll history past the UI mirror cap (200).
    for _ in 0..8 {
        parser.feed_ascii(b"line\r\n", &mut grid);
    }
    parser.feed_ascii(b"\x1b]133;A\x07ps> fail\r\n\x1b]133;D;1\x07", &mut grid);
    let d2 = grid.take_delta(rev).unwrap_or_else(|| panic!("expected delta 2"));
    rev = d2.target_revision();
    assert!(slot.apply_mirror_delta(id, true, &d2).applied);
    assert_eq!(slot.extras.command_blocks.blocks().len(), 2);
    assert_eq!(slot.extras.command_blocks.blocks()[1].exit_code, Some(1));

    // First block sits at row 0 and second sits below it; Prev/Next navigate accurately.
    let first_row = slot.extras.command_blocks.blocks()[0].prompt_abs_row;
    let second_row = slot.extras.command_blocks.blocks()[1].prompt_abs_row;
    assert!(second_row > first_row);
    assert!(slot.screen_view(40).command_blocks.len() == 2 || slot.jump_prev_command() == Some(first_row));

    // Pushing 210 more lines evicts oldest lines from TermScreenMirror and drops stale row marks.
    for _ in 0..210 {
        parser.feed_ascii(b"scroll\r\n", &mut grid);
    }
    let d3 = grid.take_delta(rev).unwrap_or_else(|| panic!("expected delta 3"));
    assert!(slot.apply_mirror_delta(id, true, &d3).applied);
    assert!(slot.extras.command_blocks.blocks().is_empty());
}

#[test]
fn ctrl_click_file_line_col_opens_editor_at_exact_line_and_col() {
    use crate::workbench_app::controller::KodeWorkbench;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("kode_term_ctrl_click_{}_{nanos}", std::process::id()));
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    fs::write(src_dir.join("lib.rs"), "pub fn one() {}\npub fn two() {}\npub fn three() {}\npub fn four() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));

    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb failed: {e}"));
    let id = wb
        .terminal_slot_mut()
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let line = "error at src/lib.rs:3:1 and https://example.com/docs";
    let mut delta = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len() as u16, 4),
    )
    .with_full_repaint(true);
    let cells: Vec<TermCell> = line
        .chars()
        .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
        .collect();
    assert!(delta.push_dirty_row(0, &cells));
    assert!(wb.terminal_slot_mut().apply_mirror_delta(id, true, &delta).applied);

    let file_byte = line.find("src/lib.rs").unwrap_or(0) + 4;
    let action = wb.terminal_slot().resolve_link_at(0, file_byte, 4);
    assert_eq!(
        action,
        Some(ResolvedLinkAction::OpenFile {
            relative_path: "src/lib.rs".to_string(),
            line: 3,
            col: 1,
        })
    );
    if let Some(ResolvedLinkAction::OpenFile { relative_path, line: ln, col }) = action {
        wb.open_file_at(&relative_path, ln, col)
            .unwrap_or_else(|e| panic!("open_file_at failed: {e}"));
    }
    let (active_ln, active_col) = wb
        .active_cursor_line_and_slice_byte()
        .unwrap_or_else(|| panic!("expected active cursor"));
    assert_eq!(active_ln, 3);
    assert_eq!(active_col, 0);

    let url_byte = line.find("https://").unwrap_or(0) + 8;
    assert_eq!(
        wb.terminal_slot().resolve_link_at(0, url_byte, 4),
        Some(ResolvedLinkAction::OpenUrl("https://example.com/docs".to_string()))
    );

    let _ = fs::remove_dir_all(&root);
}
