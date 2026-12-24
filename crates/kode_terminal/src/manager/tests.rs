// @author kongweiguang

//! Regression coverage for decoupled ownership, off-UI lifecycle, wakes, and close policy.

use super::*;
use crate::{GridDelta, TERM_ATTR_WIDE_SPACER, TerminalSession, TerminalSessionState};
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
struct MockState {
    shutdown_calls: usize,
    shutdown_delay: Duration,
}

#[derive(Debug)]
struct MockTransport {
    state: Arc<Mutex<MockState>>,
}

impl PtyTransport for MockTransport {
    fn read_output(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }

    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn resize(&mut self, _cols: u16, _rows: u16) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&mut self) -> io::Result<()> {
        let delay = lock_recover(&self.state).shutdown_delay;
        thread::sleep(delay);
        lock_recover(&self.state).shutdown_calls += 1;
        Ok(())
    }
}

fn mock_transport(state: &Arc<Mutex<MockState>>) -> Box<dyn PtyTransport> {
    Box::new(MockTransport {
        state: Arc::clone(state),
    })
}

fn wait_until(mut predicate: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
    predicate()
}

fn state_is(
    manager: &TerminalSessionManager,
    id: TerminalSessionId,
    expected: &TerminalSessionLifecycle,
) -> bool {
    manager
        .summary(id)
        .is_some_and(|summary| summary.state() == expected)
}

fn delta_text(delta: &GridDelta) -> String {
    let mut text = String::new();
    for slot in 0..delta.dirty_rows().len() {
        let Some(cells) = delta.dirty_row_cells(slot) else {
            continue;
        };
        for cell in cells {
            if cell.attr_flags & TERM_ATTR_WIDE_SPACER == 0
                && cell.scalar_or_cluster_id & 0x8000_0000 == 0
            {
                text.push(char::from_u32(cell.scalar_or_cluster_id).unwrap_or('\u{fffd}'));
            }
        }
    }
    text
}

fn wait_for_text(session: &TerminalSession, expected: &str) -> bool {
    wait_until(|| {
        session
            .wait_for_delta(Duration::from_millis(20))
            .is_some_and(|delta| delta_text(&delta).contains(expected))
    })
}

fn finish_manager(manager: &TerminalSessionManager) {
    manager.shutdown_all();
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
}

#[test]
fn independent_sessions_survive_detach_hide_and_dock_moves() {
    let manager = TerminalSessionManager::headless();
    let first = manager.insert_session(TerminalSession::loopback_for_tests(24, 5, Arc::new(|| {})));
    let second =
        manager.insert_session(TerminalSession::loopback_for_tests(24, 5, Arc::new(|| {})));
    assert!(first.is_defined());
    assert!(second.raw() > first.raw());
    assert_eq!(manager.active_session_id(), Some(first));

    let first_session = manager.session(first).expect("first session");
    let second_session = manager.session(second).expect("second session");
    first_session.feed_bytes(b"first").expect("first input");
    second_session.feed_bytes(b"second").expect("second input");
    assert!(wait_for_text(&first_session, "first"));
    assert!(wait_for_text(&second_session, "second"));

    assert!(manager.detach_view(first));
    assert!(manager.hide_view(second));
    first_session
        .feed_bytes(b"-detached")
        .expect("detached input");
    second_session.feed_bytes(b"-hidden").expect("hidden input");
    assert!(wait_for_text(&first_session, "first-detached"));
    assert!(wait_for_text(&second_session, "second-hidden"));
    assert_eq!(first_session.state(), TerminalSessionState::Running);
    assert_eq!(second_session.state(), TerminalSessionState::Running);

    assert!(manager.reattach_view_to_dock(first, "right"));
    assert!(manager.reattach_view_to_dock(second, "bottom"));
    assert!(manager.summary(first).is_some_and(|summary| {
        summary.is_view_attached() && summary.dock_slot() == Some("right")
    }));
    assert!(manager.summary(second).is_some_and(|summary| {
        summary.is_view_attached() && summary.dock_slot() == Some("bottom")
    }));
    first_session.request_full_sync().expect("first full sync");
    second_session
        .request_full_sync()
        .expect("second full sync");
    assert!(wait_for_text(&first_session, "first-detached"));
    assert!(wait_for_text(&second_session, "second-hidden"));

    assert!(manager.set_active_session(first));
    assert!(manager.close_session_async(first));
    assert_eq!(manager.active_session_id(), Some(second));
    finish_manager(&manager);
}

#[test]
fn async_spawn_registers_starting_and_publishes_running_off_ui() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let manager = TerminalSessionManager::new(Arc::new(move || {
        wake_target.fetch_add(1, Ordering::AcqRel);
    }));
    let (release_sender, release_receiver) = channel();
    let id = manager.spawn_session_async_with_factory(
        TerminalSessionMetadata::new("delayed", "mock://cwd"),
        move |wake| {
            let _ = release_receiver.recv_timeout(Duration::from_secs(2));
            thread::sleep(Duration::from_millis(30));
            Ok(TerminalSession::loopback_for_tests(16, 4, wake))
        },
    );
    assert!(id.is_defined());
    assert!(state_is(&manager, id, &TerminalSessionLifecycle::Starting));
    assert_eq!(
        manager.summary(id).expect("starting summary").title(),
        "delayed"
    );
    manager.clear_wake();
    let before = wake_count.load(Ordering::Acquire);
    release_sender.send(()).expect("release factory");
    assert!(wait_until(|| {
        state_is(&manager, id, &TerminalSessionLifecycle::Running)
            && wake_count.load(Ordering::Acquire) > before
    }));
    finish_manager(&manager);
}

#[test]
fn async_close_returns_while_reaper_sleeps_then_wakes() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let manager = TerminalSessionManager::new(Arc::new(move || {
        wake_target.fetch_add(1, Ordering::AcqRel);
    }));
    let mock = Arc::new(Mutex::new(MockState {
        shutdown_calls: 0,
        shutdown_delay: Duration::from_millis(150),
    }));
    let id = manager
        .spawn_with_transport(20, 5, mock_transport(&mock))
        .expect("mock session");
    manager.clear_wake();
    assert!(manager.close_session_async(id));
    assert_eq!(manager.pending_teardown_count(), 1);
    assert_eq!(lock_recover(&mock).shutdown_calls, 0);
    let before = wake_count.load(Ordering::Acquire);
    manager.clear_wake();
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
    assert_eq!(lock_recover(&mock).shutdown_calls, 1);
    assert!(wake_count.load(Ordering::Acquire) > before);
    assert!(!manager.summary(id).expect("closed summary").is_open());
    assert!(manager.drain_completed_teardowns().contains(&id));

    let synchronous = manager
        .spawn_with_transport(20, 5, mock_transport(&mock))
        .expect("synchronous mock session");
    manager
        .close_session(synchronous)
        .expect("synchronous close");
    assert!(
        !manager
            .summary(synchronous)
            .expect("closed summary")
            .is_open()
    );
    finish_manager(&manager);
}

#[test]
fn shutdown_during_start_completes_exactly_once() {
    let manager = TerminalSessionManager::headless();
    let (release_sender, release_receiver) = channel();
    let id =
        manager.spawn_session_async_with_factory(TerminalSessionMetadata::default(), move |wake| {
            let _ = release_receiver.recv_timeout(Duration::from_secs(2));
            Ok(TerminalSession::loopback_for_tests(12, 3, wake))
        });
    manager.shutdown_all();
    assert!(state_is(&manager, id, &TerminalSessionLifecycle::Uncertain));
    release_sender.send(()).expect("release delayed factory");
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
    let completed = manager.drain_completed_teardowns();
    assert_eq!(
        completed
            .iter()
            .filter(|candidate| **candidate == id)
            .count(),
        1
    );
    assert!(!manager.summary(id).expect("closed summary").is_open());
}

#[test]
fn close_policy_defaults_to_running_and_covers_every_state() {
    let manager = TerminalSessionManager::headless();
    let starting = insert_with_lifecycle(&manager, TerminalSessionLifecycle::Starting);
    let running = insert_with_lifecycle(&manager, TerminalSessionLifecycle::Running);
    let exited =
        insert_with_lifecycle(&manager, TerminalSessionLifecycle::Exited { code: Some(0) });
    let failed = insert_with_lifecycle(
        &manager,
        TerminalSessionLifecycle::Failed("mock failure".to_owned()),
    );
    let uncertain = insert_with_lifecycle(&manager, TerminalSessionLifecycle::Uncertain);

    assert_eq!(
        TerminalConfirmClose::default(),
        TerminalConfirmClose::Running
    );
    assert!(
        manager
            .sessions_requiring_close_confirmation(TerminalConfirmClose::Never)
            .is_empty()
    );
    let running_ids = manager
        .sessions_requiring_close_confirmation(TerminalConfirmClose::Running)
        .iter()
        .map(TerminalSessionSummary::id)
        .collect::<Vec<_>>();
    assert_eq!(running_ids, vec![starting, running, uncertain]);
    let all_ids = manager
        .sessions_requiring_close_confirmation(TerminalConfirmClose::Always)
        .iter()
        .map(TerminalSessionSummary::id)
        .collect::<Vec<_>>();
    assert_eq!(all_ids, vec![starting, running, exited, failed, uncertain]);
    finish_manager(&manager);
}

#[test]
fn output_and_failed_start_publish_wake_edges() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let manager = TerminalSessionManager::new(Arc::new(move || {
        wake_target.fetch_add(1, Ordering::AcqRel);
    }));
    let session = TerminalSession::loopback_for_tests(20, 4, Arc::new(|| {}));
    let id = manager.insert_session(session.clone());
    manager.clear_wake();
    let before_output = wake_count.load(Ordering::Acquire);
    session.feed_bytes(b"wake").expect("loopback output");
    assert!(wait_until(
        || wake_count.load(Ordering::Acquire) > before_output
    ));

    manager.clear_wake();
    let before_failure = wake_count.load(Ordering::Acquire);
    let failed = manager
        .spawn_session_async_with_factory(TerminalSessionMetadata::default(), |_| {
            Err(io::Error::other("injected startup failure"))
        });
    assert!(wait_until(|| {
        state_is(
            &manager,
            failed,
            &TerminalSessionLifecycle::Failed("injected startup failure".to_owned()),
        ) && wake_count.load(Ordering::Acquire) > before_failure
    }));
    assert!(id.is_defined());
    finish_manager(&manager);
}

#[test]
fn wake_notifier_coalesces_until_explicit_drain() {
    assert_send_sync::<TerminalSessionManager>();
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let manager = TerminalSessionManager::new(Arc::new(move || {
        wake_target.fetch_add(1, Ordering::AcqRel);
    }));
    manager.inner.notify_wake();
    manager.inner.notify_wake();
    assert_eq!(wake_count.load(Ordering::Acquire), 1);
    manager.begin_drain();
    manager.inner.notify_wake();
    assert_eq!(wake_count.load(Ordering::Acquire), 2);
    manager.begin_drain();
    assert!(manager.finish_drain(true));
    assert_eq!(wake_count.load(Ordering::Acquire), 3);
}

fn assert_send_sync<T: Send + Sync>() {}

fn insert_with_lifecycle(
    manager: &TerminalSessionManager,
    lifecycle: TerminalSessionLifecycle,
) -> TerminalSessionId {
    let id = manager.insert_session(TerminalSession::loopback_for_tests(12, 3, Arc::new(|| {})));
    let mut state = lock_recover(&manager.inner.state);
    if let Some(entry) = state.sessions.get_mut(&id) {
        entry.lifecycle = lifecycle;
    }
    id
}
