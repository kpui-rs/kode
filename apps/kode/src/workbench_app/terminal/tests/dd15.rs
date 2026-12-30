// @author kongweiguang
#![deny(unsafe_code)]

//! DD-15 regression tests for rename, close confirm, paste confirm, split parity, find, env, icons.

use std::time::{Duration, Instant};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{
    GridDelta, TermCell, TerminalConfirmClose, TerminalRevision, TerminalSessionId,
    TerminalSnapshotMeta,
};

use super::super::dialogs::{
    PasteGuard, count_paste_lines, needs_multiline_paste_confirm, should_confirm_close,
};
use super::super::env_config::parse_terminal_env_jsonc;
use super::super::find::{FindScanMode, TerminalFindState};
use super::super::layout_state::{SplitAxis, TerminalSplitTree};
use super::super::links::ResolvedLinkAction;
use super::super::{TermScreenMirror, TerminalSlot};
use crate::icons::KodeIcon;
use crate::workbench_app::emit::overlays::terminal_menu::TerminalContextAction;

fn seed_mirror_lines(slot: &mut TerminalSlot, id: TerminalSessionId, is_active: bool, lines: &[&str]) {
    let cols = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(10)
        .max(10) as u16;
    let rows = lines.len().max(4) as u16;
    let mut delta = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), cols, rows),
    )
    .with_full_repaint(true);
    for (idx, line) in lines.iter().enumerate() {
        let mut cells = vec![TermCell::BLANK; usize::from(cols)];
        for (c_idx, ch) in line.chars().enumerate() {
            if c_idx < cells.len() {
                cells[c_idx] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
            }
        }
        assert!(delta.push_dirty_row(idx as u16, &cells));
    }
    assert!(slot.apply_mirror_delta_for_test(id, is_active, &delta));
}

#[test]
fn tab_rename_persists_custom_title_restores_default_and_cancels() {
    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let default_label = slot.sessions_summary()[0].1.clone();
    assert!(!default_label.is_empty());

    // Opening rename pre-selects the current title so typing replaces it immediately.
    assert!(slot.begin_rename_session(id));
    assert!(slot.rename_state().is_some_and(|r| r.select_all));
    assert!(slot.rename_insert_text("  Build Runner  "));
    assert_eq!(
        slot.commit_rename(),
        Some((id, Some("Build Runner".to_string())))
    );
    assert_eq!(slot.sessions_summary()[0].1, "Build Runner");

    // Canceling leaves the custom title intact.
    assert!(slot.begin_rename_session(id));
    assert!(slot.rename_insert_text("Discarded"));
    assert!(slot.cancel_rename());
    assert_eq!(slot.sessions_summary()[0].1, "Build Runner");

    // Committing an empty/whitespace title restores the default shell label.
    assert!(slot.begin_rename_session(id));
    assert!(slot.rename_backspace());
    assert!(slot.rename_insert_text("   "));
    assert_eq!(slot.commit_rename(), Some((id, None)));
    assert_eq!(slot.sessions_summary()[0].1, default_label);
}

#[test]
fn per_tab_close_confirm_honors_policy_and_foreground_child_state() {
    assert!(!should_confirm_close(TerminalConfirmClose::Never, true));
    assert!(!should_confirm_close(TerminalConfirmClose::Never, false));
    assert!(should_confirm_close(TerminalConfirmClose::Always, false));
    assert!(should_confirm_close(TerminalConfirmClose::Always, true));
    assert!(!should_confirm_close(TerminalConfirmClose::Running, false));
    assert!(should_confirm_close(TerminalConfirmClose::Running, true));

    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    // Always policy prompts even on an idle session; cancel keeps it alive; confirm closes it.
    slot.set_confirm_close(TerminalConfirmClose::Always);
    assert!(!slot.request_close_session(id));
    assert_eq!(slot.pending_close().map(|p| p.session_id), Some(id));
    assert_eq!(slot.open_count(), 1);
    assert!(slot.cancel_pending_close());
    assert!(slot.pending_close().is_none());
    assert_eq!(slot.open_count(), 1);

    assert!(!slot.request_close_session(id));
    assert!(slot.confirm_pending_close());
    assert_eq!(slot.open_count(), 0);

    // Running policy closes an idle loopback shell immediately without prompting.
    let id2 = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open2 failed: {e}"));
    slot.set_confirm_close(TerminalConfirmClose::Running);
    assert!(slot.request_close_session(id2));
    assert!(slot.pending_close().is_none());
    assert_eq!(slot.open_count(), 0);
}

#[cfg(windows)]
#[test]
fn per_tab_close_confirm_detects_live_child_process_under_running_policy() {
    let mut slot = TerminalSlot::new();
    slot.set_confirm_close(TerminalConfirmClose::Running);
    let id = slot
        .open(TerminalTransport::ConPty {
            command: "pwsh.exe -NoLogo -NoProfile".to_string(),
        })
        .unwrap_or_else(|e| panic!("open conpty failed: {e}"));

    let ready_deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < ready_deadline {
        let _ = slot.poll_deltas();
        if slot.manager().session(id).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // `ping.exe` spawns a real OS foreground child process (unlike built-in `Start-Sleep`).
    let _ = slot.write_active_bytes(b"ping.exe -n 30 127.0.0.1\r\n");
    let child_deadline = Instant::now() + Duration::from_secs(10);
    let mut saw_child = false;
    while Instant::now() < child_deadline {
        if slot.manager().has_foreground_child(id) {
            saw_child = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(saw_child, "expected foreground child process for ping.exe");

    // Closing while busy must prompt and preserve the session on cancel.
    assert!(!slot.request_close_session(id));
    assert_eq!(
        slot.pending_close().map(|p| (p.session_id, p.has_foreground_child)),
        Some((id, true))
    );
    assert!(slot.cancel_pending_close());
    assert_eq!(slot.open_count(), 1);

    // Confirming reaps the session and its foreground child cleanly.
    assert!(!slot.request_close_session(id));
    assert!(slot.confirm_pending_close());
    assert_eq!(slot.open_count(), 0);
}

#[test]
fn multiline_paste_confirms_without_bracketed_paste_and_bypasses_when_bracketed_or_suppressed() {
    assert!(!needs_multiline_paste_confirm(
        "echo ok",
        PasteGuard {
            bracketed_paste: false,
            suppressed: false,
        }
    ));
    assert!(needs_multiline_paste_confirm(
        "a\nb\nc",
        PasteGuard {
            bracketed_paste: false,
            suppressed: false,
        }
    ));
    assert!(needs_multiline_paste_confirm(
        "a\r\nb",
        PasteGuard {
            bracketed_paste: false,
            suppressed: false,
        }
    ));
    assert!(!needs_multiline_paste_confirm(
        "a\nb\nc",
        PasteGuard {
            bracketed_paste: true,
            suppressed: false,
        }
    ));
    assert!(!needs_multiline_paste_confirm(
        "a\nb\nc",
        PasteGuard {
            bracketed_paste: false,
            suppressed: true,
        }
    ));
    assert_eq!(count_paste_lines("a\nb\nc"), 3);
    assert_eq!(count_paste_lines("a\r\nb\r\n"), 2);

    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));

    let payload = "line1\nline2\nline3\nline4\nline5\nline6\nline7".to_string();
    slot.paste_active_async(payload);
    let pending = slot
        .pending_paste()
        .unwrap_or_else(|| panic!("expected multiline paste confirmation"));
    assert_eq!(pending.session_id, id);
    assert_eq!(pending.line_count, 7);
    assert_eq!(pending.preview_lines.len(), 5);
    assert_eq!(pending.preview_lines[0], "line1");
    assert_eq!(pending.preview_lines[4], "line5");

    // Suppress for this session and confirm sends payload and remembers preference.
    assert_eq!(slot.toggle_pending_paste_suppress(), Some(true));
    assert!(slot.confirm_pending_paste());
    assert!(slot.pending_paste().is_none());
    assert!(slot.is_paste_confirm_suppressed(id));

    // Subsequent multiline paste in this session bypasses the prompt.
    slot.paste_active_async("x\ny".to_string());
    assert!(slot.pending_paste().is_none());

    // A fresh session with DEC ?2004h enabled bypasses safely without prompting.
    let id2 = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open2 failed: {e}"));
    let delta = GridDelta::new(
        TerminalRevision::INITIAL,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 80, 24).with_bracketed_paste(true),
    )
    .with_full_repaint(true);
    if let Some(m) = slot.mirrors.get_mut(&id2) {
        assert!(m.apply_delta(&delta));
    }
    slot.paste_active_async("one\ntwo\nthree".to_string());
    assert!(slot.pending_paste().is_none());
}

#[test]
fn split_terminal_selection_find_links_and_divider_ratio_parity() {
    let dir = std::env::temp_dir().join(format!("kode_dd15_split_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("src"));
    let _ = std::fs::write(dir.join("src/main.rs"), "fn main() {}\n");

    let mut slot = TerminalSlot::new();
    slot.set_workspace_root(Some(dir.clone()), 1);
    let left = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open left failed: {e}"));
    let right = slot
        .split_active_with_transport(SplitAxis::Vertical, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("split right failed: {e}"));

    seed_mirror_lines(&mut slot, left, false, &["error src/main.rs:12:5"]);
    seed_mirror_lines(&mut slot, right, true, &["ok hello_world error"]);

    // Left pane link resolves even while right pane is active.
    assert_eq!(
        slot.resolve_link_at_session(left, 0, 8, 8),
        Some(ResolvedLinkAction::OpenFile {
            relative_path: "src/main.rs".to_string(),
            line: 12,
            col: 5,
        })
    );

    // Per-pane selection projects only onto the pane owning the selection.
    slot.set_pending_hit_pane(Some(left));
    let _ = slot.begin_selection_drag(0, 0, 8);
    let _ = slot.end_selection_drag(0, 5, 8);
    assert_eq!(slot.selected_text().as_deref(), Some("error"));
    slot.open_find_with_query("error".to_string());
    let view = slot.screen_view(8);
    assert_eq!(view.split_panes.len(), 2);
    assert!(view.split_panes[0].selection.is_some());
    assert!(view.split_panes[1].selection.is_none());
    assert_eq!(view.split_panes[0].find_matches.len(), 1);
    assert_eq!(view.split_panes[1].find_matches.len(), 1);

    // Double-click on the same cell inside any split pane selects the full word token.
    slot.set_pending_hit_pane(Some(right));
    let _ = slot.begin_selection_drag(0, 4, 8);
    let _ = slot.begin_selection_drag(0, 4, 8);
    assert_eq!(slot.selected_text().as_deref(), Some("hello_world"));

    // Divider drag clamps to minimum 80 px and double-click resets to 0.5.
    assert!(slot.drag_split_divider(0, 10.0, 0.0, 400.0));
    assert!((slot.split_ratio_at(0).unwrap_or(0.0) - 0.2).abs() < 0.01);
    assert!(slot.reset_split_ratio(0));
    assert!((slot.split_ratio_at(0).unwrap_or(0.0) - 0.5).abs() < f32::EPSILON);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn terminal_find_supports_case_sensitive_regex_and_cursor_editing() {
    let rows = [(0_u64, "Error: E123"), (1_u64, "error: e456")];
    let cs = TerminalFindState::scan_lines_with_mode(
        "Error",
        FindScanMode {
            case_sensitive: true,
            regex: false,
        },
        &rows,
    )
    .unwrap_or_else(|e| panic!("literal failed: {e}"));
    assert_eq!(cs.len(), 1);
    assert_eq!(cs[0].abs_row, 0);

    let rx = TerminalFindState::scan_lines_with_mode(
        r"e\d+",
        FindScanMode {
            case_sensitive: false,
            regex: true,
        },
        &rows,
    )
    .unwrap_or_else(|e| panic!("regex failed: {e}"));
    assert_eq!(rx.len(), 2);
    assert_eq!((rx[0].start_byte, rx[0].end_byte), (7, 11));

    let rx_cs = TerminalFindState::scan_lines_with_mode(
        r"E\d+",
        FindScanMode {
            case_sensitive: true,
            regex: true,
        },
        &rows,
    )
    .unwrap_or_else(|e| panic!("cs regex failed: {e}"));
    assert_eq!(rx_cs.len(), 1);
    assert_eq!(rx_cs[0].abs_row, 0);

    assert!(
        TerminalFindState::scan_lines_with_mode(
            "[unclosed",
            FindScanMode {
                case_sensitive: false,
                regex: true,
            },
            &rows,
        )
        .is_err()
    );

    let mut find = TerminalFindState::default();
    find.insert_text_at_cursor("abc");
    find.move_cursor_left();
    find.insert_text_at_cursor("X");
    assert_eq!(find.query, "abXc");
    find.move_cursor_home();
    assert!(find.delete_at_cursor());
    assert_eq!(find.query, "bXc");
    find.move_cursor_end();
    assert!(find.backspace_at_cursor());
    assert_eq!(find.query, "bX");
}

#[test]
fn terminal_env_parses_jsonc_and_rejects_invalid_entries() {
    let jsonc = r#"{
        // Custom terminal environment
        "terminal.env": {
            "RUST_BACKTRACE": "1",
            "MY_APP_MODE": "dev",
            "BAD=KEY": "nope",
            "": "empty",
            "NON_STR": 42
        }
    }"#;
    let parsed = parse_terminal_env_jsonc(jsonc);
    assert_eq!(parsed.get("RUST_BACKTRACE").map(String::as_str), Some("1"));
    assert_eq!(parsed.get("MY_APP_MODE").map(String::as_str), Some("dev"));
    assert_eq!(parsed.len(), 2);

    let mut slot = TerminalSlot::new();
    slot.apply_env_from_jsonc(jsonc);
    assert_eq!(
        slot.custom_env().get("RUST_BACKTRACE").map(String::as_str),
        Some("1")
    );
}

#[test]
fn terminal_menu_uses_distinct_semantic_icons_with_no_file_placeholders() {
    let mut seen = Vec::new();
    for &(action, _) in TerminalContextAction::ALL {
        let icon = action.icon();
        assert_ne!(
            icon,
            KodeIcon::File,
            "action {action:?} must not use placeholder KodeIcon::File"
        );
        assert!(
            !seen.contains(&icon),
            "action {action:?} reuses icon {icon:?}"
        );
        seen.push(icon);
    }
    assert!(
        TerminalContextAction::ALL
            .iter()
            .any(|(a, _)| *a == TerminalContextAction::RenameSession)
    );
}

#[test]
fn split_tree_ratio_updates_and_resets_by_divider_index() {
    let mut tree = TerminalSplitTree::single(TerminalSessionId::new(1));
    assert!(tree.split_active(SplitAxis::Vertical, TerminalSessionId::new(2)));
    assert!(tree.set_ratio_at(0, 0.35));
    assert!((tree.ratio_at(0).unwrap_or(0.0) - 0.35).abs() < f32::EPSILON);
    assert!(tree.set_ratio_at(0, 0.01));
    assert!((tree.ratio_at(0).unwrap_or(0.0) - 0.15).abs() < f32::EPSILON);
    assert!(tree.reset_ratio_at(0));
    assert!((tree.ratio_at(0).unwrap_or(0.0) - 0.5).abs() < f32::EPSILON);
    let _ = TermScreenMirror::new(80, 24);
}
