// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 7B unit tests: ANSI palette quantization, style runs, selection, shortcuts, and CWD fence.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{
    GraphemeClusterSnapshot, GridDelta, TERM_ATTR_BOLD, TERM_ATTR_INVERSE, TERM_ATTR_WIDE_LEAD,
    TERM_ATTR_WIDE_SPACER, TermCell, TerminalRevision, TerminalSnapshotMeta,
};
use kpui::prelude::CaptureRequest;

use super::super::keymap::{TerminalShortcut, classify_terminal_shortcut, encode_terminal_key};
use super::super::palette::{
    ANSI_BG_SLOTS, ANSI_FG_SLOTS, BG_DEFAULT, DEFAULT_FG_RGBA, quantize_bg_rgba, quantize_fg_rgba,
    quantize_rgb_bg, quantize_rgb_fg, quantize_xterm_bg, quantize_xterm_fg, xterm_index_to_rgba,
};
use super::super::selection::{TermPos, TerminalSelection};
use super::super::shell_selector::{TerminalContextAction, resolve_spawn_cwd};
use super::super::{MAX_SCROLLBACK_LINES, TermScreenMirror, TerminalSlot};
use super::ascii_row;

const MOD_SHIFT: u16 = 1;
const MOD_CONTROL: u16 = 2;

#[test]
fn ansi_palette_quantizes_16_256_and_rgb_into_fixed_33_fg_16_bg_slots() {
    assert_eq!(ANSI_FG_SLOTS, 33);
    assert_eq!(ANSI_BG_SLOTS, 16);

    assert_eq!(quantize_fg_rgba(0, false), 0);
    assert_eq!(quantize_fg_rgba(DEFAULT_FG_RGBA, false), 0);
    assert_eq!(quantize_bg_rgba(0), BG_DEFAULT);

    // Exact normal ANSI red (1) promotes to bright red (9) when bold is set.
    let red = 0xCD31_31FF;
    let bright_red = 0xF14C_4CFF;
    assert_eq!(quantize_fg_rgba(red, false), 2);
    assert_eq!(quantize_fg_rgba(red, true), 10);
    assert_eq!(quantize_fg_rgba(bright_red, false), 10);
    assert_eq!(quantize_bg_rgba(red), 1);

    // Every xterm-256 index maps deterministically inside the fixed 33/16 bounds.
    for index in 0..=255_u8 {
        let fg = quantize_xterm_fg(index, false);
        let fg_bold = quantize_xterm_fg(index, true);
        let bg = quantize_xterm_bg(index);
        assert!(usize::from(fg) < ANSI_FG_SLOTS);
        assert!(usize::from(fg_bold) < ANSI_FG_SLOTS);
        assert!(usize::from(bg) < ANSI_BG_SLOTS);
    }
    assert_eq!(xterm_index_to_rgba(196), 0xFF00_00FF);

    // Arbitrary RGB truecolor values quantize strictly inside static palette ranges.
    for r in [0_u8, 64, 128, 200, 255] {
        for g in [0_u8, 100, 220] {
            for b in [0_u8, 128, 255] {
                let fg = quantize_rgb_fg(r, g, b);
                let bg = quantize_rgb_bg(r, g, b);
                assert!((1..ANSI_FG_SLOTS).contains(&usize::from(fg)));
                assert!(usize::from(bg) < ANSI_BG_SLOTS);
            }
        }
    }
}

#[test]
fn style_runs_align_cjk_combining_and_inverse_cells() {
    let mut mirror = TermScreenMirror::new(10, 2);
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut init = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 10, 2)).with_full_repaint(true);
    let red = 0xCD31_31FF;
    let blue = 0x2472_C8FF;
    let cluster_id = 0x8000_0001;
    let row0 = [
        TermCell::from_char('\u{4E2D}', red, blue, TERM_ATTR_WIDE_LEAD | TERM_ATTR_BOLD),
        TermCell::from_char(' ', red, blue, TERM_ATTR_WIDE_SPACER),
        TermCell {
            scalar_or_cluster_id: cluster_id,
            fg_rgba: 0x0DBC_79FF,
            bg_rgba: 0,
            attr_flags: 0,
            hyperlink_or_cluster_tag: 1,
        },
        TermCell::from_char('Z', DEFAULT_FG_RGBA, 0, TERM_ATTR_INVERSE),
        TermCell::BLANK,
        TermCell::BLANK,
        TermCell::BLANK,
        TermCell::BLANK,
        TermCell::BLANK,
        TermCell::BLANK,
    ];
    init.push_grapheme(GraphemeClusterSnapshot {
        scalar_or_cluster_id: cluster_id,
        generation: 1,
        text: "e\u{0301}".to_string(),
    });
    assert!(init.push_dirty_row(0, &row0));
    let mut plain_row = vec![TermCell::BLANK; 10];
    for (idx, ch) in "plain".chars().enumerate() {
        plain_row[idx] = TermCell::from_char(ch, DEFAULT_FG_RGBA, 0, 0);
    }
    assert!(init.push_dirty_row(1, &plain_row));
    assert!(mirror.apply_delta(&init));

    let line0 = &mirror.screen_lines()[0];
    let runs0 = &mirror.screen_style_runs()[0];
    assert_eq!(line0, "\u{4E2D}e\u{0301}Z");
    assert_eq!(runs0.len(), 3);
    for run in runs0 {
        assert!(line0.is_char_boundary(run.start_byte as usize));
        assert!(line0.is_char_boundary(run.end_byte as usize));
        assert!(run.start_byte < run.end_byte);
    }
    assert_eq!(runs0[0].fg_idx, 10);
    assert_eq!(runs0[0].bg_idx, 4);
    assert!(mirror.screen_style_runs()[1].is_empty());
}

#[test]
fn style_runs_survive_scrollback_promotion_and_alt_screen() {
    let mut mirror = TermScreenMirror::new(10, 2);
    let mut prev = TerminalRevision::INITIAL;
    let red = 0xCD31_31FF;
    let mut init = GridDelta::new(
        prev,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 10, 2),
    )
    .with_full_repaint(true);
    assert!(init.push_dirty_row(0, &ascii_row("boot", 10)));
    assert!(mirror.apply_delta(&init));
    prev = TerminalRevision::new(1);

    let total_scrolls = MAX_SCROLLBACK_LINES + 5;
    for step in 1..=total_scrolls {
        let next = TerminalRevision::new(prev.raw() + 1);
        let mut d = GridDelta::new(
            prev,
            TerminalSnapshotMeta::new(next, 10, 2).with_scrollback_lines(step as u32),
        )
        .with_full_repaint(true);
        let mut colored = ascii_row(&format!("S{step}"), 10);
        colored[0].fg_rgba = red;
        assert!(d.push_dirty_row(0, &colored));
        assert!(d.push_dirty_row(1, &ascii_row(&format!("T{step}"), 10)));
        assert!(mirror.apply_delta(&d));
        prev = next;
    }
    assert_eq!(mirror.scrollback_len(), MAX_SCROLLBACK_LINES);
    let win = mirror.visible_window(MAX_SCROLLBACK_LINES, 2);
    assert_eq!(win.lines.len(), win.style_runs.len());
    assert!(!win.style_runs[0].is_empty());

    let enter_rev = TerminalRevision::new(prev.raw() + 1);
    let mut enter_alt = GridDelta::new(
        prev,
        TerminalSnapshotMeta::new(enter_rev, 10, 2)
            .with_alternate_screen(true)
            .with_scrollback_lines(total_scrolls as u32),
    )
    .with_full_repaint(true);
    assert!(enter_alt.push_dirty_row(0, &ascii_row("ALT", 10)));
    let enter_out = mirror.apply_delta_with_invalidation(&enter_alt);
    assert!(enter_out.applied && enter_out.invalidate_selection);

    let exit_rev = TerminalRevision::new(enter_rev.raw() + 1);
    let mut exit_alt = GridDelta::new(
        enter_rev,
        TerminalSnapshotMeta::new(exit_rev, 10, 2).with_scrollback_lines(total_scrolls as u32),
    )
    .with_full_repaint(true);
    assert!(exit_alt.push_dirty_row(0, &ascii_row("BACK", 10)));
    let exit_out = mirror.apply_delta_with_invalidation(&exit_alt);
    assert!(exit_out.applied && exit_out.invalidate_selection);
    let restored = mirror.visible_window(MAX_SCROLLBACK_LINES, 2);
    assert_eq!(restored.lines.len(), restored.style_runs.len());
    assert!(!restored.style_runs[0].is_empty());
}

#[test]
fn mouse_drag_selection_extracts_unicode_and_clears_on_resize_or_clear() {
    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    if let Some(mirror) = slot.mirrors.get_mut(&id) {
        let r0 = TerminalRevision::INITIAL;
        let r1 = TerminalRevision::new(1);
        let mut init =
            GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 10, 2)).with_full_repaint(true);
        let row0 = [
            TermCell::from_char('\u{4F60}', DEFAULT_FG_RGBA, 0, TERM_ATTR_WIDE_LEAD),
            TermCell::from_char(' ', DEFAULT_FG_RGBA, 0, TERM_ATTR_WIDE_SPACER),
            TermCell::from_char('\u{597D}', DEFAULT_FG_RGBA, 0, TERM_ATTR_WIDE_LEAD),
            TermCell::from_char(' ', DEFAULT_FG_RGBA, 0, TERM_ATTR_WIDE_SPACER),
            TermCell::from_char('!', DEFAULT_FG_RGBA, 0, 0),
            TermCell::BLANK,
            TermCell::BLANK,
            TermCell::BLANK,
            TermCell::BLANK,
            TermCell::BLANK,
        ];
        assert!(init.push_dirty_row(0, &row0));
        assert!(init.push_dirty_row(1, &ascii_row("kode", 10)));
        assert!(mirror.apply_delta(&init));
    }

    assert_eq!(slot.begin_selection_drag(0, 2, 2), CaptureRequest::Start);
    assert_eq!(slot.update_selection_drag(1, 2, 2), CaptureRequest::Keep);
    assert_eq!(slot.end_selection_drag(1, 2, 2), CaptureRequest::Release);
    assert_eq!(slot.selected_text().as_deref(), Some("\u{597D}!\nko"));

    // Right-click menu enables Copy when a selection is active.
    let menu = slot.context_menu_items();
    assert_eq!(
        menu.iter().map(|item| item.label).collect::<Vec<_>>(),
        vec![
            "terminal-menu-copy",
            "terminal-menu-paste",
            "terminal-menu-select-all",
            "terminal-menu-clear-screen",
            "terminal-new-tab",
            "terminal-close-tab",
        ]
    );
    assert!(
        menu.iter()
            .any(|item| item.action == TerminalContextAction::Copy && item.enabled)
    );

    // Clear scrollback drops active selection and returns CaptureRequest cleanly.
    assert!(slot.clear_active_scrollback());
    assert_eq!(slot.selected_text(), None);

    // Select-all captures the entire buffer and clear_selection resets it cleanly.
    assert!(slot.select_all_active());
    assert_eq!(
        slot.selected_text().as_deref(),
        Some("\u{4F60}\u{597D}!\nkode")
    );
    assert_eq!(slot.clear_selection(), CaptureRequest::Keep);
    assert_eq!(slot.selected_text(), None);

    // Standalone selection state machine honors reverse drags and select_all.
    let mut sel = TerminalSelection::new();
    assert_eq!(sel.begin_drag(TermPos::new(1, 4)), CaptureRequest::Start);
    assert_eq!(sel.capture_state(), CaptureRequest::Start);
    assert_eq!(sel.end_drag(TermPos::new(0, 2)), CaptureRequest::Release);
    assert_eq!(
        sel.normalized_range(),
        Some((TermPos::new(0, 2), TermPos::new(1, 4)))
    );

    // Resizing the active mirror invalidates any live selection via poll_deltas semantics.
    let mirror = slot
        .mirrors
        .get_mut(&id)
        .unwrap_or_else(|| panic!("expected mirror"));
    let resize_delta = GridDelta::new(
        TerminalRevision::new(1),
        TerminalSnapshotMeta::new(TerminalRevision::new(2), 14, 2),
    )
    .with_full_repaint(true);
    let outcome = mirror.apply_delta_with_invalidation(&resize_delta);
    assert!(outcome.applied);
    assert!(outcome.invalidate_selection);
}

#[test]
fn shortcuts_distinguish_ctrl_shift_k_from_ctrl_l_and_auto_snap_on_keystroke() {
    assert_eq!(
        classify_terminal_shortcut(0x43, MOD_CONTROL | MOD_SHIFT),
        Some(TerminalShortcut::Copy)
    );
    assert_eq!(
        classify_terminal_shortcut(0x56, MOD_CONTROL | MOD_SHIFT),
        Some(TerminalShortcut::Paste)
    );
    assert_eq!(
        classify_terminal_shortcut(0x4B, MOD_CONTROL | MOD_SHIFT),
        Some(TerminalShortcut::ClearScrollback)
    );
    // Ctrl+L must never be hijacked as a local shortcut; it sends form-feed to the shell.
    assert_eq!(classify_terminal_shortcut(0x4C, MOD_CONTROL), None);
    assert_eq!(
        encode_terminal_key(0x4C, MOD_CONTROL),
        Some(b"\x0c".as_slice())
    );

    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    if let Some(mirror) = slot.mirrors.get_mut(&id) {
        let mut prev = TerminalRevision::INITIAL;
        let mut init = GridDelta::new(
            prev,
            TerminalSnapshotMeta::new(TerminalRevision::new(1), 8, 2),
        )
        .with_full_repaint(true);
        assert!(init.push_dirty_row(0, &ascii_row("L0", 8)));
        assert!(init.push_dirty_row(1, &ascii_row("L1", 8)));
        assert!(mirror.apply_delta(&init));
        prev = TerminalRevision::new(1);
        for step in 1..=6 {
            let next = TerminalRevision::new(prev.raw() + 1);
            let mut d = GridDelta::new(
                prev,
                TerminalSnapshotMeta::new(next, 8, 2).with_scrollback_lines(step),
            )
            .with_full_repaint(true);
            assert!(d.push_dirty_row(0, &ascii_row(&format!("R{step}"), 8)));
            assert!(d.push_dirty_row(1, &ascii_row(&format!("B{step}"), 8)));
            assert!(mirror.apply_delta(&d));
            prev = next;
        }
    }
    assert!(slot.scroll_active(-4, 2));
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(4)
    );

    // Typing through &self write_active_bytes snaps view immediately and flushes on drain.
    slot.write_active_bytes(b"\x0c")
        .unwrap_or_else(|error| panic!("write failed: {error}"));
    let view = slot.screen_view(2);
    assert_eq!(view.lines, vec!["R6", "B6"]);
    assert!(slot.flush_pending_snap());
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(0)
    );

    // Explicit snap_active_to_bottom resets scroll_offset immediately.
    assert!(slot.scroll_active(-3, 2));
    assert!(slot.snap_active_to_bottom());
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(0)
    );

    // Ctrl+Shift+K clears scrollback lines completely.
    assert!(slot.clear_active_scrollback());
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scrollback_len),
        Some(0)
    );
}

#[test]
fn workspace_gen_fences_cwd_resolution_and_status_copy_is_chinese() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("kode_w7_term_cwd_{}_{nanos}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let missing = dir.join("deleted_workspace");

    // Stale workspace_gen is rejected.
    assert_eq!(resolve_spawn_cwd(Some(&dir), 1, 2), None);
    // Valid directory resolves directly without fallback.
    let valid = resolve_spawn_cwd(Some(&dir), 2, 2);
    assert_eq!(
        valid.as_ref().and_then(|r| r.working_dir.as_deref()),
        Some(dir.as_path())
    );
    assert_eq!(valid.as_ref().map(|r| r.fell_back), Some(false));
    // Deleted directory falls back safely to None (OS default).
    let fallback = resolve_spawn_cwd(Some(&missing), 2, 2);
    assert_eq!(
        fallback.as_ref().and_then(|r| r.working_dir.as_deref()),
        None
    );
    assert_eq!(fallback.as_ref().map(|r| r.fell_back), Some(true));

    let mut slot = TerminalSlot::new();
    assert_eq!(
        slot.status_label(),
        crate::workbench_app::i18n::tr("terminal-status-ready")
    );
    slot.set_workspace_root(Some(dir.clone()), 5);
    assert_eq!(slot.workspace_gen(), 5);
    assert!(
        slot.open_in(TerminalTransport::LoopbackForTests, Some(&dir), 4)
            .is_err()
    );
    assert!(
        slot.open_in(TerminalTransport::LoopbackForTests, Some(&missing), 5)
            .is_ok()
    );
    assert_eq!(
        slot.status_label(),
        crate::workbench_app::i18n::tr_count("terminal-status-active", 1)
    );
    assert!(
        slot.open_in(TerminalTransport::LoopbackForTests, Some(&dir), 5)
            .is_ok()
    );
    assert_eq!(
        slot.status_label(),
        crate::workbench_app::i18n::tr_count("terminal-status-active", 2)
    );

    // Host shell discovery returns real executable paths.
    let shells = slot.available_shells();
    assert!(!shells.is_empty());
    for shell in shells {
        assert!(!shell.label.is_empty());
        assert!(Path::new(&shell.command).is_file());
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn byte_offset_to_cell_col_handles_ascii_and_wide_cjk() {
    let line = "a中b文c";
    assert_eq!(
        crate::workbench_app::terminal::byte_offset_to_cell_col(line, 0),
        0
    );
    assert_eq!(
        crate::workbench_app::terminal::byte_offset_to_cell_col(line, 1),
        1
    );
    // The wide CJK glyph occupies 3 UTF-8 bytes and 2 terminal display cells.
    assert_eq!(
        crate::workbench_app::terminal::byte_offset_to_cell_col(line, 4),
        3
    );
    assert_eq!(
        crate::workbench_app::terminal::byte_offset_to_cell_col(line, 5),
        4
    );
    assert_eq!(
        crate::workbench_app::terminal::byte_offset_to_cell_col(line, 8),
        6
    );
    assert_eq!(
        crate::workbench_app::terminal::byte_offset_to_cell_col(line, 9),
        7
    );
}
