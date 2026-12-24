// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for `TermScreenMirror`, key encoding, and loopback `TerminalSlot` end-to-end flow.

use std::time::{Duration, Instant};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{
    GraphemeClusterSnapshot, GridDelta, TERM_ATTR_WIDE_LEAD, TERM_ATTR_WIDE_SPACER, TermCell,
    TerminalConfirmClose, TerminalRevision, TerminalSnapshotMeta,
};

use super::{MAX_SCROLLBACK_LINES, TermScreenMirror, TerminalSlot, encode_terminal_key};
use crate::fixture::host::AsyncWakeHandle;

/// Packs a plain ASCII slice into fixed `cols` cells, padding trailing slots with blank spaces.
fn ascii_row(text: &str, cols: usize) -> Vec<TermCell> {
    let mut row = vec![TermCell::BLANK; cols];
    for (idx, ch) in text.chars().take(cols).enumerate() {
        row[idx] = TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0);
    }
    row
}

#[test]
fn scrollback_offset_with_cursor_above_viewport_does_not_underflow() {
    let mirror = TermScreenMirror::new(80, 24);
    let (visible, cursor) = mirror.visible_lines(3, 11);
    assert_eq!(visible.len(), 11);
    assert_eq!(cursor, None);
}

#[test]
fn mirror_applies_full_repaint_and_incremental_dirty_rows() {
    let mut mirror = TermScreenMirror::new(6, 3);
    let r0 = TerminalRevision::INITIAL;
    let r1 = r0.next().unwrap_or(r0);
    let meta1 = TerminalSnapshotMeta::new(r1, 6, 3).with_cursor(2, 0);
    let mut full = GridDelta::new(r0, meta1).with_full_repaint(true);
    assert!(full.push_dirty_row(0, &ascii_row("hi", 6)));
    assert!(full.push_dirty_row(1, &ascii_row("row1", 6)));
    assert!(full.push_dirty_row(2, &ascii_row("row2", 6)));
    assert!(mirror.apply_delta(&full));
    assert_eq!(mirror.cols(), 6);
    assert_eq!(mirror.rows(), 3);
    assert!(!mirror.is_alternate_screen());
    assert_eq!(mirror.last_revision(), r1);
    assert_eq!(mirror.cursor_col(), 2);
    assert_eq!(mirror.cursor_row(), 0);
    assert_eq!(mirror.screen_lines(), &["hi", "row1", "row2"]);

    let r2 = r1.next().unwrap_or(r1);
    let meta2 = TerminalSnapshotMeta::new(r2, 6, 3).with_cursor(4, 1);
    let mut patch = GridDelta::new(r1, meta2);
    assert!(patch.push_dirty_row(1, &ascii_row("ok!!", 6)));
    assert!(mirror.apply_delta(&patch));
    assert_eq!(mirror.last_revision(), r2);
    assert_eq!(mirror.screen_lines(), &["hi", "ok!!", "row2"]);
    assert_eq!(mirror.visible_lines(0, 3).1, Some((1, 4)));
}

#[test]
fn mirror_detects_revision_gap_and_recovers_on_full_repaint() {
    let mut mirror = TermScreenMirror::new(4, 2);
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut first = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 4, 2)).with_full_repaint(true);
    assert!(first.push_dirty_row(0, &ascii_row("ab", 4)));
    assert!(mirror.apply_delta(&first));

    // Non-full delta skipping revision 1 -> 2 must be rejected without mutating mirror state.
    let gap = GridDelta::new(
        TerminalRevision::new(2),
        TerminalSnapshotMeta::new(TerminalRevision::new(3), 4, 2).with_cursor(3, 1),
    );
    assert!(!mirror.apply_delta(&gap));
    assert_eq!(mirror.cols(), 4);
    assert_eq!(mirror.rows(), 2);
    assert!(!mirror.is_alternate_screen());
    assert_eq!(mirror.last_revision(), r1);
    assert_eq!(mirror.screen_lines(), &["ab", ""]);

    // Full repaint recovers even from a skipped base revision.
    let mut recovery = GridDelta::new(
        TerminalRevision::new(2),
        TerminalSnapshotMeta::new(TerminalRevision::new(3), 4, 2).with_cursor(1, 0),
    )
    .with_full_repaint(true);
    assert!(recovery.push_dirty_row(0, &ascii_row("sync", 4)));
    assert!(mirror.apply_delta(&recovery));
    assert_eq!(mirror.last_revision(), TerminalRevision::new(3));
    assert_eq!(mirror.screen_lines(), &["sync", ""]);
}

#[test]
fn mirror_skips_wide_char_spacers_and_resolves_grapheme_sidecars() {
    let mut mirror = TermScreenMirror::new(6, 1);
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut delta = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 6, 1).with_cursor(5, 0))
        .with_full_repaint(true);
    let cluster_id = 0x8000_0001;
    let cluster_cell = TermCell {
        scalar_or_cluster_id: cluster_id,
        fg_rgba: 0xFFFF_FFFF,
        bg_rgba: 0,
        attr_flags: 0,
        hyperlink_or_cluster_tag: 7,
    };
    let row = [
        TermCell::from_char('\u{4E2D}', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_LEAD),
        TermCell::from_char(' ', 0xFFFF_FFFF, 0, TERM_ATTR_WIDE_SPACER),
        TermCell::from_char('A', 0xFFFF_FFFF, 0, 0),
        cluster_cell,
        TermCell::BLANK,
        TermCell::BLANK,
    ];
    delta.push_grapheme(GraphemeClusterSnapshot {
        scalar_or_cluster_id: cluster_id,
        generation: 7,
        text: "e\u{0301}".to_string(),
    });
    assert!(delta.push_dirty_row(0, &row));
    assert!(mirror.apply_delta(&delta));
    assert_eq!(mirror.screen_lines(), &["\u{4E2D}Ae\u{0301}"]);
}

#[test]
fn mirror_caps_scrollback_ring_and_slices_visible_window() {
    let mut mirror = TermScreenMirror::new(8, 2);
    let mut prev_rev = TerminalRevision::INITIAL;
    let mut scrollback = 0_u32;

    // Seed initial 2-line screen.
    let next_rev = TerminalRevision::new(prev_rev.raw() + 1);
    let mut init =
        GridDelta::new(prev_rev, TerminalSnapshotMeta::new(next_rev, 8, 2)).with_full_repaint(true);
    assert!(init.push_dirty_row(0, &ascii_row("L0", 8)));
    assert!(init.push_dirty_row(1, &ascii_row("L1", 8)));
    assert!(mirror.apply_delta(&init));
    prev_rev = next_rev;

    // Push more scrolls than MAX_SCROLLBACK_LINES to prove bounded retention.
    let total_scrolls = MAX_SCROLLBACK_LINES + 25;
    for step in 1..=total_scrolls {
        scrollback = scrollback.saturating_add(1);
        let next_rev = TerminalRevision::new(prev_rev.raw() + 1);
        let top_label = format!("L{step}");
        let bottom_label = format!("L{}", step + 1);
        let meta = TerminalSnapshotMeta::new(next_rev, 8, 2)
            .with_cursor(0, 1)
            .with_scrollback_lines(scrollback);
        let mut delta = GridDelta::new(prev_rev, meta).with_full_repaint(true);
        assert!(delta.push_dirty_row(0, &ascii_row(&top_label, 8)));
        assert!(delta.push_dirty_row(1, &ascii_row(&bottom_label, 8)));
        assert!(mirror.apply_delta(&delta));
        prev_rev = next_rev;
    }

    assert_eq!(mirror.scrollback_len(), MAX_SCROLLBACK_LINES);
    let (live, cursor) = mirror.visible_lines(0, 2);
    assert_eq!(
        live,
        &[
            format!("L{total_scrolls}"),
            format!("L{}", total_scrolls + 1)
        ]
    );
    assert_eq!(cursor, Some((1, 0)));

    let (scrolled, scrolled_cursor) = mirror.visible_lines(2, 2);
    assert_eq!(scrolled.len(), 2);
    assert_eq!(scrolled_cursor, None);
    assert_eq!(scrolled[0], format!("L{}", total_scrolls - 2));
}

#[test]
fn key_encoder_maps_navigation_editing_and_control_chords() {
    assert_eq!(encode_terminal_key(0x0D, 0), Some(b"\r".as_slice()));
    assert_eq!(encode_terminal_key(0x08, 0), Some(b"\x7f".as_slice()));
    assert_eq!(encode_terminal_key(0x09, 0), Some(b"\t".as_slice()));
    assert_eq!(encode_terminal_key(0x1B, 0), Some(b"\x1b".as_slice()));
    assert_eq!(encode_terminal_key(0x26, 0), Some(b"\x1b[A".as_slice()));
    assert_eq!(encode_terminal_key(0x28, 0), Some(b"\x1b[B".as_slice()));
    assert_eq!(encode_terminal_key(0x27, 0), Some(b"\x1b[C".as_slice()));
    assert_eq!(encode_terminal_key(0x25, 0), Some(b"\x1b[D".as_slice()));
    assert_eq!(encode_terminal_key(0x24, 0), Some(b"\x1b[H".as_slice()));
    assert_eq!(encode_terminal_key(0x23, 0), Some(b"\x1b[F".as_slice()));
    assert_eq!(encode_terminal_key(0x2E, 0), Some(b"\x1b[3~".as_slice()));
    assert_eq!(encode_terminal_key(0x21, 0), Some(b"\x1b[5~".as_slice()));
    assert_eq!(encode_terminal_key(0x22, 0), Some(b"\x1b[6~".as_slice()));
    assert_eq!(encode_terminal_key(0x43, 2), Some(b"\x03".as_slice()));
    assert_eq!(encode_terminal_key(0x44, 2), Some(b"\x04".as_slice()));
    assert_eq!(encode_terminal_key(0x4C, 2), Some(b"\x0c".as_slice()));
    assert_eq!(encode_terminal_key(0x5A, 2), Some(b"\x1a".as_slice()));
    // Unmapped modifiers must not accidentally emit plain sequences.
    assert_eq!(encode_terminal_key(0x26, 4), None);
    assert_eq!(encode_terminal_key(0x4A, 2), None);
}

#[test]
fn loopback_session_echo_roundtrip_and_wake_integration() {
    let mut slot = TerminalSlot::new();
    let wake = AsyncWakeHandle::default();
    slot.set_wake_handle(wake.clone());
    let id1 = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("loopback open failed: {error}"));
    assert!(wake.take(), "opening a session should signal wake handle");

    assert!(slot.switch_session(id1));
    assert_eq!(slot.sessions_summary().len(), 1);
    assert!(slot.sessions_summary()[0].2);
    assert_eq!(
        slot.confirm_close_blockers(TerminalConfirmClose::Never)
            .len(),
        0
    );
    assert_eq!(
        slot.confirm_close_blockers(TerminalConfirmClose::Running)
            .len(),
        1
    );

    slot.resize_active(60, 12);
    slot.write_active_bytes(b"hello kode")
        .unwrap_or_else(|error| panic!("write failed: {error}"));

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut saw_echo = false;
    while Instant::now() < deadline {
        if slot.poll_deltas() {
            let view = slot.screen_view(12);
            if view.lines.iter().any(|line| line.contains("hello kode")) {
                saw_echo = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_echo, "expected loopback echo in visible mirror lines");

    let mirror = slot
        .active_mirror()
        .unwrap_or_else(|| panic!("expected active screen mirror"));
    let (visible, cursor) = mirror.visible_lines(0, 12);
    assert!(visible.iter().any(|line| line.contains("hello kode")));
    assert!(cursor.is_some());

    // Idle poll with no new output must stay false to avoid busy redraw loops.
    assert!(!slot.poll_deltas());
    // ensure_default_session is a no-op when a session is already open.
    assert!(slot.ensure_default_session("nonexistent-shell").is_ok());
    assert_eq!(slot.open_count(), 1);
}

#[test]
fn paste_active_async_handles_small_and_large_payloads_on_loopback() {
    let mut slot = TerminalSlot::new();
    let _id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("loopback open failed: {error}"));
    slot.paste_active_async("small-paste".to_string());
    let large = "A".repeat(70 * 1024);
    slot.paste_active_async(large);

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_small = false;
    while Instant::now() < deadline {
        let _ = slot.poll_deltas();
        if let Some(mirror) = slot.active_mirror()
            && mirror
                .visible_lines(0, 24)
                .0
                .iter()
                .any(|line| line.contains("small-paste") || line.contains("AAAA"))
        {
            saw_small = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_small, "expected async paste output on loopback session");
}

#[test]
fn mirror_reflow_reconciles_scrollback_on_row_and_col_resize() {
    let mut mirror = TermScreenMirror::new(8, 7);
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut init = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 8, 7)).with_full_repaint(true);
    for row in 0..7_u16 {
        assert!(init.push_dirty_row(row, &ascii_row(&format!("R{row}"), 8)));
    }
    assert!(mirror.apply_delta(&init));

    // Scroll 3 rows into history while staying at 8x7.
    let r2 = TerminalRevision::new(2);
    let mut scrolled = GridDelta::new(
        r1,
        TerminalSnapshotMeta::new(r2, 8, 7).with_scrollback_lines(3),
    )
    .with_full_repaint(true);
    for row in 0..7_u16 {
        assert!(scrolled.push_dirty_row(row, &ascii_row(&format!("S{row}"), 8)));
    }
    assert!(mirror.apply_delta(&scrolled));
    assert_eq!(mirror.scrollback_len(), 3);
    assert!(mirror.scroll_by(-2, 7));
    assert_eq!(mirror.scroll_offset(), 2);

    // Expanding height to 32 absorbs all history (`scrollback_lines == 0`): no stale prefix.
    let r3 = TerminalRevision::new(3);
    let mut expanded = GridDelta::new(
        r2,
        TerminalSnapshotMeta::new(r3, 8, 32).with_scrollback_lines(0),
    )
    .with_full_repaint(true);
    assert!(expanded.push_dirty_row(0, &ascii_row("R0", 8)));
    assert!(mirror.apply_delta(&expanded));
    assert_eq!(mirror.scrollback_len(), 0);
    assert_eq!(mirror.scroll_offset(), 0);

    // Reflow across width change clears pre-reflow history even if scrollback count stays > 0.
    let r4 = TerminalRevision::new(4);
    let mut wid = GridDelta::new(
        r3,
        TerminalSnapshotMeta::new(r4, 12, 32).with_scrollback_lines(2),
    )
    .with_full_repaint(true);
    assert!(wid.push_dirty_row(0, &ascii_row("W0", 12)));
    assert!(mirror.apply_delta(&wid));
    assert_eq!(mirror.scrollback_len(), 0);
    assert_eq!(mirror.scroll_offset(), 0);
}

#[test]
fn terminal_slot_keeps_scroll_offset_isolated_per_session() {
    let mut slot = TerminalSlot::new();
    let id_a = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("open A failed: {error}"));
    let id_b = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("open B failed: {error}"));

    // Populate session A's mirror with 5 history lines so scrolling moves A's offset.
    assert!(slot.switch_session(id_a));
    if let Some(mirror_a) = slot.mirrors.get_mut(&id_a) {
        let r0 = TerminalRevision::INITIAL;
        let r1 = TerminalRevision::new(1);
        let mut init =
            GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 8, 4)).with_full_repaint(true);
        assert!(init.push_dirty_row(0, &ascii_row("A0", 8)));
        assert!(mirror_a.apply_delta(&init));
        let r2 = TerminalRevision::new(2);
        let mut pushed = GridDelta::new(
            r1,
            TerminalSnapshotMeta::new(r2, 8, 4).with_scrollback_lines(4),
        )
        .with_full_repaint(true);
        for row in 0..4_u16 {
            assert!(pushed.push_dirty_row(row, &ascii_row(&format!("A{row}"), 8)));
        }
        assert!(mirror_a.apply_delta(&pushed));
    }
    assert!(slot.scroll_active(-3, 4));
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(3)
    );

    // Switching to B must show B at live offset 0, never inheriting A's scrollback position.
    assert!(slot.switch_session(id_b));
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(0)
    );

    // Returning to A preserves A's own offset; closing A promotes B still at offset 0.
    assert!(slot.switch_session(id_a));
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(3)
    );
    assert!(slot.close_active());
    assert_eq!(slot.active_session_raw(), Some(id_b.raw()));
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(0)
    );
}

#[test]
fn mirror_preserves_alt_screen_rows_and_drops_absorbed_capped_scrollback() {
    let mut mirror = TermScreenMirror::new(6, 3);
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut alt_init = GridDelta::new(
        r0,
        TerminalSnapshotMeta::new(r1, 6, 3).with_alternate_screen(true),
    )
    .with_full_repaint(true);
    assert!(alt_init.push_dirty_row(0, &ascii_row("top", 6)));
    assert!(alt_init.push_dirty_row(1, &ascii_row("mid", 6)));
    assert!(alt_init.push_dirty_row(2, &ascii_row("bot", 6)));
    assert!(mirror.apply_delta(&alt_init));

    let r2 = TerminalRevision::new(2);
    let mut alt_patch = GridDelta::new(
        r1,
        TerminalSnapshotMeta::new(r2, 6, 3).with_alternate_screen(true),
    );
    assert!(alt_patch.push_dirty_row(1, &ascii_row("edit", 6)));
    assert!(mirror.apply_delta(&alt_patch));
    assert_eq!(mirror.screen_lines(), &["top", "edit", "bot"]);

    // Accumulate 205 history lines (200 retained), then grow height by 5 rows.
    let mut primary = TermScreenMirror::new(6, 2);
    let mut prev = TerminalRevision::INITIAL;
    let mut init = GridDelta::new(
        prev,
        TerminalSnapshotMeta::new(TerminalRevision::new(1), 6, 2),
    )
    .with_full_repaint(true);
    assert!(init.push_dirty_row(0, &ascii_row("L0", 6)));
    assert!(init.push_dirty_row(1, &ascii_row("L1", 6)));
    assert!(primary.apply_delta(&init));
    prev = TerminalRevision::new(1);
    for step in 1..=(MAX_SCROLLBACK_LINES + 5) {
        let next = TerminalRevision::new(prev.raw() + 1);
        let mut d = GridDelta::new(
            prev,
            TerminalSnapshotMeta::new(next, 6, 2).with_scrollback_lines(step as u32),
        )
        .with_full_repaint(true);
        assert!(d.push_dirty_row(0, &ascii_row(&format!("L{step}"), 6)));
        assert!(d.push_dirty_row(1, &ascii_row(&format!("L{}", step + 1), 6)));
        assert!(primary.apply_delta(&d));
        prev = next;
    }
    assert_eq!(primary.scrollback_len(), MAX_SCROLLBACK_LINES);
    let next = TerminalRevision::new(prev.raw() + 1);
    let mut expanded = GridDelta::new(
        prev,
        TerminalSnapshotMeta::new(next, 6, 7).with_scrollback_lines(MAX_SCROLLBACK_LINES as u32),
    )
    .with_full_repaint(true);
    assert!(expanded.push_dirty_row(0, &ascii_row("L200", 6)));
    assert!(primary.apply_delta(&expanded));
    assert_eq!(primary.scrollback_len(), MAX_SCROLLBACK_LINES - 5);
}
