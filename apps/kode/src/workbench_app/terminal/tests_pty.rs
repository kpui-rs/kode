// @author kongweiguang
#![deny(unsafe_code)]

//! Wave G / WP-G1 unit tests for `TrueColor` WCAG guard, resize settle, dual-dock, find, and cwd.

use std::path::Path;
use std::time::{Duration, Instant};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{GridDelta, TERM_ATTR_BOLD, TERM_ATTR_ITALIC, TERM_ATTR_UNDERLINE, TermCell};
use kode_terminal::{TerminalRevision, TerminalSessionId, TerminalSnapshotMeta};

use super::find::{TERMINAL_FIND_HEIGHT_PX, TERMINAL_FIND_WIDTH_PX, TerminalFindState};
use super::layout_state::{
    BOTTOM_TERMINAL_DEFAULT_H, BOTTOM_TERMINAL_MIN_H, COMMAND_BLOCK_GUTTER_PX,
    EDITOR_MIN_W_FOR_TERMINAL, RIGHT_TERMINAL_DEFAULT_W, RIGHT_TERMINAL_MIN_W, SplitAxis,
    SplitNode, TerminalDockPlacement, TerminalSplitTree, can_show_dual_dock,
};
use super::shell_escape::escape_path_for_shell;
use super::shell_escape::{RESIZE_SETTLE_MS, ShellEscapeKind, TerminalResizeDebouncer};
use super::style_runs::{
    STYLE_FLAG_BOLD, STYLE_FLAG_HYPERLINK, STYLE_FLAG_ITALIC, STYLE_FLAG_UNDERLINE,
    decode_row_cells_styled,
};
use super::truecolor::{DEFAULT_MIN_CONTRAST_RATIO, resolve_truecolor_rgba, wcag_contrast_ratio};
use super::{TerminalSlot, cwd_actions};
use crate::workbench_app::emit::overlays::terminal_menu::TerminalContextAction;

#[test]
fn terminal_open_at_respects_abs_dir_with_existing_session() {
    let base = std::env::temp_dir().join(format!("kode_wp_g1_cwd_{}", std::process::id()));
    let repo_root = base.join("repo");
    let dir_a = repo_root.join("a");
    let dir_b = repo_root.join("b");
    let _ = std::fs::create_dir_all(&dir_a);
    let _ = std::fs::create_dir_all(&dir_b);

    let mut slot = TerminalSlot::new();
    slot.set_workspace_root(Some(repo_root.clone()), 1);

    let id_a = slot
        .open_in(TerminalTransport::LoopbackForTests, None, 1)
        .unwrap_or_else(|e| panic!("open session A failed: {e}"));
    slot.session_cwds.insert(id_a, dir_a.clone());

    // Calling open_in_directory_preserving_root with a different directory must NOT reuse id_a
    // and must NEVER mutate global workspace_root.
    let err_or_id = slot.open_in_directory_preserving_root("definitely-not-a-shell-xyz", &dir_b);
    match err_or_id {
        Ok(id_b) => {
            assert_ne!(id_a, id_b);
            assert_eq!(slot.session_cwd(id_b), Some(dir_b.as_path()));
        }
        Err(_) => {
            // Even if spawning a bogus shell fails, session A stays intact and root is preserved.
            assert_eq!(slot.session_cwd(id_a), Some(dir_a.as_path()));
        }
    }
    assert_eq!(slot.workspace_root(), Some(repo_root.as_path()));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn terminal_truecolor_roundtrip_and_wcag_guard() {
    // High-contrast 24-bit TrueColor passes through losslessly with zero quantization.
    let fg = 0x38BD_F8FF;
    let bg = 0x1E1F_22FF;
    let (out_fg, out_bg) = resolve_truecolor_rgba(fg, bg, DEFAULT_MIN_CONTRAST_RATIO);
    assert_eq!(out_fg, fg);
    assert_eq!(out_bg, bg);
    assert!(wcag_contrast_ratio(out_fg, out_bg) >= DEFAULT_MIN_CONTRAST_RATIO);

    // Near-invisible dark text on dark background is lifted until contrast >= 3.0.
    let bad_fg = 0x2223_26FF;
    let (lifted_fg, lifted_bg) = resolve_truecolor_rgba(bad_fg, bg, DEFAULT_MIN_CONTRAST_RATIO);
    assert_ne!(lifted_fg, bad_fg);
    assert_eq!(lifted_bg, bg);
    assert!(wcag_contrast_ratio(lifted_fg, lifted_bg) >= DEFAULT_MIN_CONTRAST_RATIO);

    // Style-run decoding preserves exact 24-bit RGBA, Bold/Italic/Underline, and OSC-8 tag.
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut delta = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 2, 1)).with_full_repaint(true);
    let mut cell = TermCell::from_char(
        'X',
        fg,
        bg,
        TERM_ATTR_BOLD | TERM_ATTR_ITALIC | TERM_ATTR_UNDERLINE,
    );
    cell.hyperlink_or_cluster_tag = 7;
    assert!(delta.push_dirty_row(0, &[cell, TermCell::BLANK]));
    let (text, runs) = decode_row_cells_styled(delta.dirty_row_cells(0).unwrap_or(&[]), &delta);
    assert_eq!(text, "X");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].fg_rgba, fg);
    assert_eq!(runs[0].bg_rgba, bg);
    assert_eq!(runs[0].hyperlink_tag, 7);
    assert_ne!(runs[0].flags & STYLE_FLAG_BOLD, 0);
    assert_ne!(runs[0].flags & STYLE_FLAG_ITALIC, 0);
    assert_ne!(runs[0].flags & STYLE_FLAG_UNDERLINE, 0);
    assert_ne!(runs[0].flags & STYLE_FLAG_HYPERLINK, 0);
}

#[test]
fn terminal_resize_settle_coalesces_storm() {
    assert_eq!(RESIZE_SETTLE_MS, 150);
    let mut debouncer = TerminalResizeDebouncer::default();
    let t0 = Instant::now();
    for step in 0..20_u16 {
        debouncer.record_resize(
            t0 + Duration::from_millis(u64::from(step) * 20),
            80 + step,
            24,
        );
        assert_eq!(
            debouncer.poll_due(t0 + Duration::from_millis(u64::from(step) * 20 + 50)),
            None
        );
    }
    let last_event = t0 + Duration::from_millis(19 * 20);
    assert_eq!(
        debouncer.poll_due(last_event + Duration::from_millis(149)),
        None
    );
    assert_eq!(
        debouncer.poll_due(last_event + Duration::from_millis(150)),
        Some((99, 24))
    );
    // Subsequent poll emits nothing until another resize arrives.
    assert_eq!(
        debouncer.poll_due(last_event + Duration::from_millis(500)),
        None
    );

    // Confirm TerminalSlot debounced wrapper settles only after 150ms.
    let mut slot = TerminalSlot::new();
    slot.record_resize_debounced(t0, 120, 36);
    assert!(!slot.poll_debounced_resize(t0 + Duration::from_millis(149)));
    assert!(slot.poll_debounced_resize(t0 + Duration::from_millis(150)));
}

#[test]
fn shell_escape_blocks_injection_across_dialects() {
    let payload = "C:/dir/it's\n$(whoami)\r\0\"%PATH%";
    let ps = escape_path_for_shell(payload, ShellEscapeKind::PowerShell);
    assert!(!ps.contains('\n') && !ps.contains('\r') && !ps.contains('\0'));
    assert!(ps.starts_with('\'') && ps.ends_with('\'') && ps.contains("it''s"));

    let posix = escape_path_for_shell(payload, ShellEscapeKind::Posix);
    assert!(!posix.contains('\n') && !posix.contains('\r') && !posix.contains('\0'));
    assert!(posix.contains("'\\''"));

    let cmd = escape_path_for_shell(payload, ShellEscapeKind::Cmd);
    assert!(!cmd.contains('\n') && !cmd.contains('\r') && !cmd.contains('\0'));
    assert!(cmd.contains("%%PATH%%") && cmd.contains("\"\""));

    // cwd_actions delegates to the same sanitizer so both paths remain identical.
    assert_eq!(
        cwd_actions::shell_escape_dir(Path::new(payload), cwd_actions::ShellQuoteKind::PowerShell),
        ps
    );
}

#[test]
fn terminal_find_gen_fences_and_wraps() {
    assert!((TERMINAL_FIND_WIDTH_PX - 260.0).abs() < f32::EPSILON);
    assert!((TERMINAL_FIND_HEIGHT_PX - 28.0).abs() < f32::EPSILON);

    let mut find = TerminalFindState::default();
    let g1 = find.begin_search("error".to_string());
    let g2 = find.begin_search("warn".to_string());
    let rows = [(0_u64, "Error: boom"), (1_u64, "WARN: one warn: two")];
    let stale = TerminalFindState::scan_lines("error", false, &rows);
    assert!(!find.apply_results(g1, stale));
    let fresh = TerminalFindState::scan_lines("warn", false, &rows);
    assert_eq!(fresh.len(), 2);
    assert!(find.apply_results(g2, fresh));
    assert_eq!(find.active_idx, 0);
    assert_eq!(find.select_next().map(|m| m.abs_row), Some(1));
    assert_eq!(find.active_idx, 1);
    assert_eq!(find.select_next().map(|m| m.start_byte), Some(0));
    assert_eq!(find.select_prev().map(|m| m.start_byte), Some(10));
}

#[test]
fn terminal_dual_dock_and_split_tree_invariants() {
    assert!((BOTTOM_TERMINAL_DEFAULT_H - 240.0).abs() < f32::EPSILON);
    assert!((BOTTOM_TERMINAL_MIN_H - 96.0).abs() < f32::EPSILON);
    assert!((RIGHT_TERMINAL_DEFAULT_W - 288.0).abs() < f32::EPSILON);
    assert!((RIGHT_TERMINAL_MIN_W - 260.0).abs() < f32::EPSILON);
    assert!((EDITOR_MIN_W_FOR_TERMINAL - 320.0).abs() < f32::EPSILON);
    assert!((COMMAND_BLOCK_GUTTER_PX - 14.0).abs() < f32::EPSILON);
    assert_eq!(
        TerminalDockPlacement::default(),
        TerminalDockPlacement::Bottom
    );
    assert_ne!(TerminalDockPlacement::Right, TerminalDockPlacement::Bottom);
    assert_ne!(TerminalDockPlacement::EditorTab, TerminalDockPlacement::Bottom);
    assert!(can_show_dual_dock(1280.0, 40.0, 4.0));
    assert!(!can_show_dual_dock(500.0, 40.0, 4.0));

    let s1 = TerminalSessionId::new(1);
    let s2 = TerminalSessionId::new(2);
    let s3 = TerminalSessionId::new(3);
    let mut tree = TerminalSplitTree::single(s1);
    assert!(tree.split_active(SplitAxis::Vertical, s2));
    assert!(tree.split_active(SplitAxis::Horizontal, s3));
    assert_eq!(tree.leaf_count(), 3);
    if let SplitNode::Branch { ratio, .. } = &mut tree.root {
        *ratio = 0.01;
    }
    tree.clamp_ratios();
    if let SplitNode::Branch { ratio, .. } = tree.root {
        assert!((ratio - 0.15).abs() < f32::EPSILON);
    }
}

#[test]
fn terminal_context_menu_all_9_grouped_actions_wired() {
    assert_eq!(TerminalContextAction::ALL.len(), 9);
    assert_eq!(TerminalContextAction::ALL[0].0, TerminalContextAction::Copy);
    assert_eq!(
        TerminalContextAction::ALL[7].0,
        TerminalContextAction::Restart
    );
    assert_eq!(
        TerminalContextAction::ALL[8].0,
        TerminalContextAction::CloseSession
    );
}

#[test]
fn terminal_resize_50x_forwards_exact_rows_and_cols_to_pty() {
    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("loopback open failed: {error}"));
    for step in 0..50_u16 {
        let cols = 60 + step % 21;
        let rows = 8 + step % 17;
        slot.resize_active(cols, rows);
        assert_eq!(
            slot.desired_size(),
            (cols, rows),
            "desired size drift at step {step}"
        );
        assert_eq!(
            slot.last_synced_resize(),
            Some((id, cols, rows)),
            "PTY resize not synced at step {step}"
        );
    }
}
