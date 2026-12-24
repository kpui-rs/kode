// @author kongweiguang
#![deny(unsafe_code)]

//! Scrollback reconciliation, alt-screen round-trip, and session-isolation tests.

use kode_terminal::driver::TerminalTransport;
use kode_terminal::{GridDelta, TerminalRevision, TerminalSnapshotMeta};

use super::super::{MAX_SCROLLBACK_LINES, TermScreenMirror, TerminalSlot};
use super::ascii_row;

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

    assert!(slot.switch_session(id_b));
    assert_eq!(
        slot.active_mirror().map(TermScreenMirror::scroll_offset),
        Some(0)
    );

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

#[test]
fn mirror_preserves_history_across_alt_screen_and_full_ring_shrink() {
    let mut mirror = TermScreenMirror::new(6, 4);
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut init = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 6, 4)).with_full_repaint(true);
    for row in 0..4_u16 {
        assert!(init.push_dirty_row(row, &ascii_row(&format!("P{row}"), 6)));
    }
    assert!(mirror.apply_delta(&init));

    let r2 = TerminalRevision::new(2);
    let mut pushed = GridDelta::new(
        r1,
        TerminalSnapshotMeta::new(r2, 6, 4).with_scrollback_lines(2),
    )
    .with_full_repaint(true);
    for row in 0..4_u16 {
        assert!(pushed.push_dirty_row(row, &ascii_row(&format!("Q{row}"), 6)));
    }
    assert!(mirror.apply_delta(&pushed));
    assert_eq!(mirror.scrollback_len(), 2);

    let r3 = TerminalRevision::new(3);
    let mut enter_alt = GridDelta::new(
        r2,
        TerminalSnapshotMeta::new(r3, 6, 4)
            .with_alternate_screen(true)
            .with_scrollback_lines(2),
    )
    .with_full_repaint(true);
    assert!(enter_alt.push_dirty_row(0, &ascii_row("ALT0", 6)));
    assert!(mirror.apply_delta(&enter_alt));
    assert_eq!(mirror.scrollback_len(), 0);

    let r4 = TerminalRevision::new(4);
    let mut exit_alt = GridDelta::new(
        r3,
        TerminalSnapshotMeta::new(r4, 6, 4).with_scrollback_lines(2),
    )
    .with_full_repaint(true);
    for row in 0..4_u16 {
        assert!(exit_alt.push_dirty_row(row, &ascii_row(&format!("Q{row}"), 6)));
    }
    assert!(mirror.apply_delta(&exit_alt));
    assert_eq!(mirror.scrollback_len(), 2);
    assert_eq!(mirror.visible_lines(4, 2).0, &["P0", "P1"]);

    let r5 = TerminalRevision::new(5);
    let mut shrunk = GridDelta::new(
        r4,
        TerminalSnapshotMeta::new(r5, 6, 2).with_scrollback_lines(2),
    )
    .with_full_repaint(true);
    assert!(shrunk.push_dirty_row(0, &ascii_row("Q2", 6)));
    assert!(shrunk.push_dirty_row(1, &ascii_row("Q3", 6)));
    assert!(mirror.apply_delta(&shrunk));
    assert_eq!(mirror.scrollback_len(), 2);
    assert_eq!(mirror.visible_lines(2, 2).0, &["Q0", "Q1"]);
}
