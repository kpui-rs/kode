// @author kongweiguang

//! Rollback, stale-frame recovery, and component lifecycle tests.

use super::{TerminalDriver, TerminalMsg, TerminalProps, TerminalViewState};
use crate::TerminalRevision;
use kpui::kernel::{ComponentDriver, MountCtx, ReadCtx, SlotWriter, StoreState, Tx, UnmountCtx};
use kpui::types::{Revision, ScopeId};
use std::time::{Duration, Instant};

#[test]
fn view_state_checkpoint_rolls_back_and_reconstructs_without_generic_clone_impl() {
    let props = TerminalProps::new(32, 8);
    let mut mount = MountCtx::new(ScopeId::INVALID);
    let mut state = TerminalDriver::mount(&props, &mut mount).expect("terminal mount");
    let checkpoint = state.checkpoint();
    state.revision = TerminalRevision::new(77);
    state.needs_full_sync = true;
    state.rollback(checkpoint.clone());
    assert_eq!(state.revision(), TerminalRevision::INITIAL);
    assert!(!state.needs_full_sync());

    let rebuilt = TerminalViewState::reconstruct(&checkpoint);
    assert_eq!(rebuilt.revision(), TerminalRevision::INITIAL);
    let read = ReadCtx::new(ScopeId::INVALID, Revision::INITIAL);
    let mut writer = SlotWriter::new();
    TerminalDriver::emit(&rebuilt, &props, &read, &mut writer);
    assert!(!writer.has_error());

    let mut tx = Tx::new();
    let changed = TerminalProps::new(40, 10);
    assert!(matches!(
        TerminalDriver::on_props_changed(&mut state, &props, &changed, &mut tx),
        Ok(kpui::kernel::PropsChangeOutcome::KeepCurrentChunk)
    ));
    TerminalDriver::update(&mut state, &changed, TerminalMsg::Poll, &mut tx)
        .expect("component update");

    let session = state.session.clone();
    TerminalDriver::unmount(state, &mut UnmountCtx::new(ScopeId::INVALID));
    session.shutdown().expect("worker cleanup");
    assert!(session.is_worker_joined());
}

#[test]
fn retained_screen_renders_combining_cjk_and_emoji_clusters_without_replacement() {
    let props = TerminalProps::new(40, 4);
    let mut mount = MountCtx::new(ScopeId::INVALID);
    let mut state = TerminalDriver::mount(&props, &mut mount).expect("terminal mount");
    let deadline = Instant::now() + Duration::from_secs(1);
    while state.screen_row(3).is_none() && Instant::now() < deadline {
        state.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(state.screen_row(3).map(|row| row.len()), Some(40));

    state
        .session
        .feed_bytes("e\u{301} 界 👨‍👩‍👧‍👦 🇺🇸 ❤️".as_bytes())
        .expect("write grapheme fixture");
    std::thread::sleep(Duration::from_millis(25));
    state.poll();
    let rendered = state.rendered_row(0).expect("retained first row");
    assert!(rendered.starts_with("e\u{301} 界 👨‍👩‍👧‍👦 🇺🇸 ❤️"));
    assert!(!rendered.contains('\u{fffd}'));
    assert_eq!(state.screen_row(3).map(|row| row.len()), Some(40));

    let session = state.session.clone();
    let _ = session.shutdown();
    assert!(session.is_worker_joined());
}

#[test]
fn stale_delta_requests_full_rebuild_then_accepts_full_snapshot() {
    let props = TerminalProps::new(24, 4);
    let mut mount = MountCtx::new(ScopeId::INVALID);
    let mut state = TerminalDriver::mount(&props, &mut mount).expect("terminal mount");
    let initial = state
        .session
        .wait_for_delta(Duration::from_secs(1))
        .expect("initial delta");
    state.revision = initial.target_revision();
    state.meta = Some(*initial.meta());
    state.latest_delta = Some(initial);

    state.revision = TerminalRevision::new(91);
    state
        .session
        .feed_bytes(b"stale-base\r\n")
        .expect("loopback write");
    std::thread::sleep(Duration::from_millis(20));
    state.poll();
    assert!(state.needs_full_sync());
    assert_eq!(state.revision(), TerminalRevision::new(91));

    std::thread::sleep(Duration::from_millis(20));
    state.poll();
    assert!(!state.needs_full_sync());
    assert!(
        state
            .latest_delta()
            .is_some_and(|delta| delta.is_full_repaint())
    );
    let session = state.session.clone();
    let _ = session.shutdown();
    assert!(session.is_worker_joined());
}
