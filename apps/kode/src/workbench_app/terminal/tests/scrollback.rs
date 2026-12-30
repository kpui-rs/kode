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

/// Seeds a loopback session's mirror with `rows` visible height and `scrollback` history lines.
fn seed_scrollback_mirror(slot: &mut TerminalSlot, id: kode_terminal::TerminalSessionId, rows: u16, scrollback: u32) {
    let Some(mirror) = slot.mirrors.get_mut(&id) else {
        panic!("expected mirror for session {id:?}");
    };
    let r0 = TerminalRevision::INITIAL;
    let r1 = TerminalRevision::new(1);
    let mut init = GridDelta::new(r0, TerminalSnapshotMeta::new(r1, 8, rows)).with_full_repaint(true);
    for row in 0..rows {
        assert!(init.push_dirty_row(row, &ascii_row(&format!("I{row}"), 8)));
    }
    assert!(mirror.apply_delta(&init));
    let mut prev = r1;
    let mut pushed_total = 0_u32;
    while pushed_total < scrollback {
        let step = (scrollback - pushed_total).min(u32::from(rows));
        pushed_total += step;
        let next = TerminalRevision::new(prev.raw() + 1);
        let mut delta = GridDelta::new(
            prev,
            TerminalSnapshotMeta::new(next, 8, rows).with_scrollback_lines(pushed_total),
        )
        .with_full_repaint(true);
        for row in 0..rows {
            assert!(delta.push_dirty_row(row, &ascii_row(&format!("S{pushed_total}_{row}"), 8)));
        }
        assert!(mirror.apply_delta(&delta));
        prev = next;
    }
}

#[test]
fn shift_page_home_end_scroll_local_scrollback_and_clamp() {
    use super::super::keymap::{TerminalShortcut, classify_terminal_shortcut};

    const MOD_SHIFT: u16 = 1;
    const VK_PRIOR: u32 = 0x21;
    const VK_NEXT: u32 = 0x22;
    const VK_END: u32 = 0x23;
    const VK_HOME: u32 = 0x24;

    assert_eq!(classify_terminal_shortcut(VK_PRIOR, MOD_SHIFT), Some(TerminalShortcut::ScrollPageUp));
    assert_eq!(classify_terminal_shortcut(VK_NEXT, MOD_SHIFT), Some(TerminalShortcut::ScrollPageDown));
    assert_eq!(classify_terminal_shortcut(VK_HOME, MOD_SHIFT), Some(TerminalShortcut::ScrollToTop));
    assert_eq!(classify_terminal_shortcut(VK_END, MOD_SHIFT), Some(TerminalShortcut::ScrollToBottom));

    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    // 4 visible rows with 10 lines of scrollback => max scroll offset is 10.
    seed_scrollback_mirror(&mut slot, id, 4, 10);
    assert_eq!(slot.screen_view(4).scroll_offset, 0);

    assert!(slot.scroll_active_page_up());
    assert_eq!(slot.screen_view(4).scroll_offset, 4);
    assert!(slot.scroll_active_page_up());
    assert_eq!(slot.screen_view(4).scroll_offset, 8);
    // Clamps cleanly to max_scrollback (10) instead of overflowing.
    assert!(slot.scroll_active_page_up());
    assert_eq!(slot.screen_view(4).scroll_offset, 10);
    assert!(!slot.scroll_active_page_up());
    assert_eq!(slot.screen_view(4).scroll_offset, 10);

    assert!(slot.scroll_active_page_down());
    assert_eq!(slot.screen_view(4).scroll_offset, 6);
    assert!(slot.scroll_active_to_top());
    assert_eq!(slot.screen_view(4).scroll_offset, 10);
    assert!(slot.snap_active_to_bottom());
    assert_eq!(slot.screen_view(4).scroll_offset, 0);
    // Clamps cleanly at 0 when already at live bottom.
    assert!(!slot.scroll_active_page_down());
    assert_eq!(slot.screen_view(4).scroll_offset, 0);

    // Alt-screen has zero scrollback so page-up stays clamped at 0.
    if let Some(mirror) = slot.mirrors.get_mut(&id) {
        let rev = mirror.last_revision();
        let mut alt = GridDelta::new(
            rev,
            TerminalSnapshotMeta::new(TerminalRevision::new(rev.raw() + 1), 8, 4)
                .with_alternate_screen(true),
        )
        .with_full_repaint(true);
        assert!(alt.push_dirty_row(0, &ascii_row("ALT", 8)));
        assert!(mirror.apply_delta(&alt));
    }
    assert!(!slot.scroll_active_page_up());
    assert_eq!(slot.screen_view(4).scroll_offset, 0);
}

#[test]
fn scroll_to_bottom_and_clear_scrollback_reset_offset() {
    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    seed_scrollback_mirror(&mut slot, id, 4, 12);

    assert!(slot.scroll_active_to_top());
    assert_eq!(slot.screen_view(4).scroll_offset, 12);
    let gen_before_snap = slot.delta_gen();
    assert!(slot.snap_active_to_bottom());
    assert_eq!(slot.screen_view(4).scroll_offset, 0);
    assert!(slot.delta_gen() > gen_before_snap);

    assert!(slot.scroll_active_page_up());
    assert_eq!(slot.screen_view(4).scroll_offset, 4);
    assert!(slot.clear_active_scrollback());
    assert_eq!(slot.screen_view(4).scroll_offset, 0);
    assert_eq!(slot.active_mirror().map(TermScreenMirror::scrollback_len), Some(0));
}

#[test]
fn restart_session_preserves_tab_slot_title_cwd_and_split_tree() {
    let base = std::env::temp_dir().join(format!("kode_w24_restart_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&base);
    let mut slot = TerminalSlot::new();
    let tab_a = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open tab_a failed: {e}"));
    let tab_b = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open tab_b failed: {e}"));
    let tab_c = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("open tab_c failed: {e}"));

    slot.set_custom_title(tab_b, Some("Build".to_string()));
    slot.session_cwds.insert(tab_b, base.clone());
    seed_scrollback_mirror(&mut slot, tab_b, 4, 8);
    assert!(slot.switch_session(tab_b));
    assert!(slot.scroll_active_page_up());
    assert_eq!(slot.screen_view(4).scroll_offset, 4);

    // Mount tab_b inside a split tree alongside tab_a to verify ratio/position preservation.
    let mut tree = super::super::layout_state::TerminalSplitTree::single(tab_a);
    assert!(tree.split_active(super::super::layout_state::SplitAxis::Vertical, tab_b));
    assert!(tree.set_ratio_at(0, 0.35));
    slot.extras.split_tree = Some(tree);

    let restarted = slot
        .restart_session_with_transport(tab_b, TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|e| panic!("restart failed: {e}"));
    assert_ne!(restarted, tab_b);
    assert!(
        !slot.manager().summary(tab_b).is_some_and(|s| s.is_open()),
        "restarted source session must be closed"
    );
    assert_eq!(slot.active_session_raw(), Some(restarted.raw()));
    assert_eq!(slot.session_cwd(restarted), Some(base.as_path()));
    assert_eq!(slot.screen_view(4).scroll_offset, 0);

    let summaries = slot.sessions_summary();
    assert_eq!(summaries.len(), 3);
    assert_eq!(summaries[0].0, tab_a);
    assert_eq!(summaries[1].0, restarted);
    assert_eq!(summaries[1].1, "Build");
    assert!(summaries[1].2);
    assert_eq!(summaries[2].0, tab_c);

    let tree_after = slot
        .extras
        .split_tree
        .as_ref()
        .unwrap_or_else(|| panic!("split tree lost on restart"));
    assert_eq!(tree_after.leaves(), vec![tab_a, restarted]);
    assert_eq!(tree_after.active_leaf, restarted);
    assert!((tree_after.ratio_at(0).unwrap_or(0.0) - 0.35).abs() < f32::EPSILON);

    // Closing everything and calling restart_active returns an explicit error instead of panicking.
    let mut empty = TerminalSlot::new();
    assert!(empty.restart_active().is_err());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn terminal_g1_header_and_menu_actions_wire_scroll_clear_and_restart() {
    use crate::fixture::create_workbench_runtime;
    use crate::workbench_app::emit::overlays::terminal_menu::TerminalContextAction;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::messages::terminal_g1::{
        RAW_ACTION_BASE, RAW_CLEAR_SCROLLBACK, RAW_SCROLL_TO_BOTTOM,
    };
    use crate::workbench_app::shell_state::PanelId;
    use kode_core::WorkbenchSettings;
    use kpui::host::HeadlessHost;
    use kpui::prelude::{Px, Size};
    use kpui::types::WindowId;

    let base = std::env::temp_dir().join(format!("kode_w24_g1_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&base);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut session =
        create_workbench_runtime(&WorkbenchSettings::default(), host, &base, WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
        .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
    let id = {
        let mut c = session.controller.borrow_mut();
        let sid = c
            .terminal_slot_mut()
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open loopback: {e}"));
        seed_scrollback_mirror(c.terminal_slot_mut(), sid, 4, 10);
        assert!(c.terminal_slot_mut().scroll_active_page_up());
        assert_eq!(c.terminal_slot().screen_view(4).scroll_offset, 4);
        sid
    };

    session
        .dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_SCROLL_TO_BOTTOM))
        .unwrap_or_else(|e| panic!("scroll to bottom dispatch: {e}"));
    assert_eq!(session.controller.borrow().terminal_slot().screen_view(4).scroll_offset, 0);

    {
        let mut c = session.controller.borrow_mut();
        assert!(c.terminal_slot_mut().scroll_active_page_up());
    }
    session
        .dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_CLEAR_SCROLLBACK))
        .unwrap_or_else(|e| panic!("clear scrollback dispatch: {e}"));
    assert_eq!(
        session.controller.borrow().terminal_slot().active_mirror().map(TermScreenMirror::scrollback_len),
        Some(0)
    );
    assert_eq!(session.controller.borrow().terminal_slot().active_session_raw(), Some(id.raw()));

    let restart_idx = TerminalContextAction::ALL
        .iter()
        .position(|(a, _)| *a == TerminalContextAction::Restart)
        .unwrap_or_else(|| panic!("Restart action missing from menu"));
    assert_eq!(restart_idx, 12);
    let _ = RAW_ACTION_BASE + restart_idx as u64;
    let _ = std::fs::remove_dir_all(&base);
}
