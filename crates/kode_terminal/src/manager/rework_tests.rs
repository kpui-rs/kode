// @author kongweiguang

//! Regressions for independent reapers and observable transport cleanup failures.

use super::{TerminalSessionId, TerminalSessionLifecycle, TerminalSessionManager};
use crate::{PtyTransport, TerminalSessionState};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug)]
enum ShutdownBehavior {
    Block {
        started: Arc<AtomicBool>,
        finished: Arc<AtomicBool>,
        release: Arc<Barrier>,
    },
    Count(Arc<AtomicUsize>),
    Fail {
        started: Arc<AtomicBool>,
        release: Arc<Barrier>,
    },
}

#[derive(Debug)]
struct TestTransport {
    behavior: ShutdownBehavior,
}

impl PtyTransport for TestTransport {
    fn read_output(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }

    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn resize(&mut self, _cols: u16, _rows: u16) -> io::Result<()> {
        Ok(())
    }

    /// Exercises the real worker cleanup boundary with a barrier, counter, or injected error.
    fn shutdown(&mut self) -> io::Result<()> {
        match &self.behavior {
            ShutdownBehavior::Block {
                started,
                finished,
                release,
            } => {
                started.store(true, Ordering::Release);
                let _ = release.wait();
                finished.store(true, Ordering::Release);
                Ok(())
            }
            ShutdownBehavior::Count(calls) => {
                calls.fetch_add(1, Ordering::AcqRel);
                Ok(())
            }
            ShutdownBehavior::Fail { started, release } => {
                started.store(true, Ordering::Release);
                let _ = release.wait();
                Err(io::Error::other("reap failed"))
            }
        }
    }
}

/// Boxes one mock for worker ownership while the test retains only synchronization handles.
fn transport(behavior: ShutdownBehavior) -> Box<dyn PtyTransport> {
    Box::new(TestTransport { behavior })
}

/// Polls observable state with a bounded deadline instead of relying on fixed timing delays.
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

/// Compares immutable manager snapshots without exposing internal mutexes to assertions.
fn state_is(
    manager: &TerminalSessionManager,
    id: TerminalSessionId,
    expected: &TerminalSessionLifecycle,
) -> bool {
    manager
        .summary(id)
        .is_some_and(|summary| summary.state() == expected)
}

/// Stops admission and joins every remaining reaper so each test leaves no live worker.
fn finish_manager(manager: &TerminalSessionManager) {
    manager.shutdown_all();
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
}

/// Proves a barrier-blocked transport cannot prevent an independent session from closing.
#[test]
fn blocked_session_shutdown_does_not_stall_independent_session() {
    let manager = TerminalSessionManager::headless();
    let a_started = Arc::new(AtomicBool::new(false));
    let a_finished = Arc::new(AtomicBool::new(false));
    let a_release = Arc::new(Barrier::new(2));
    let a = manager
        .spawn_with_transport(
            8,
            2,
            transport(ShutdownBehavior::Block {
                started: Arc::clone(&a_started),
                finished: Arc::clone(&a_finished),
                release: Arc::clone(&a_release),
            }),
        )
        .expect("blocked session");
    let b_calls = Arc::new(AtomicUsize::new(0));
    let b = manager
        .spawn_with_transport(
            8,
            2,
            transport(ShutdownBehavior::Count(Arc::clone(&b_calls))),
        )
        .expect("independent session");

    assert!(manager.close_session_async(a));
    assert!(wait_until(|| a_started.load(Ordering::Acquire)));
    assert!(manager.close_session_async(b));
    assert!(wait_until(|| {
        manager.summary(b).is_some_and(|summary| {
            !summary.is_open()
                && matches!(
                    summary.state(),
                    TerminalSessionLifecycle::Exited { code: None }
                )
        })
    }));
    assert_eq!(b_calls.load(Ordering::Acquire), 1);
    assert!(!a_finished.load(Ordering::Acquire));
    assert!(state_is(&manager, a, &TerminalSessionLifecycle::Uncertain));
    assert!(!manager.wait_all_for_shutdown(Duration::from_millis(20)));

    let _ = a_release.wait();
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
    assert!(a_finished.load(Ordering::Acquire));
    assert!(state_is(
        &manager,
        a,
        &TerminalSessionLifecycle::Exited { code: None }
    ));
    assert!(!manager.summary(a).expect("closed A").is_open());
    finish_manager(&manager);
}

/// Proves cleanup errors remain visible as manager failures and produce a fresh wake edge.
#[test]
fn transport_shutdown_error_records_failure_and_fires_wake() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let manager = TerminalSessionManager::new(Arc::new(move || {
        wake_target.fetch_add(1, Ordering::AcqRel);
    }));
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(Barrier::new(2));
    let id = manager
        .spawn_with_transport(
            8,
            2,
            transport(ShutdownBehavior::Fail {
                started: Arc::clone(&started),
                release: Arc::clone(&release),
            }),
        )
        .expect("failing shutdown session");
    let session = manager.session(id).expect("live session handle");

    assert!(manager.close_session_async(id));
    assert!(wait_until(|| started.load(Ordering::Acquire)));
    manager.clear_wake();
    let before = wake_count.load(Ordering::Acquire);
    let _ = release.wait();

    let expected = TerminalSessionLifecycle::Failed(String::from("shutdown failed: reap failed"));
    assert!(wait_until(|| state_is(&manager, id, &expected)));
    assert!(wake_count.load(Ordering::Acquire) > before);
    assert!(!matches!(
        manager.summary(id).expect("failed summary").state(),
        TerminalSessionLifecycle::Exited { .. }
    ));
    assert_eq!(session.state(), TerminalSessionState::Faulted);
    let repeated = session
        .shutdown()
        .expect_err("shutdown error must remain observable to every clone");
    assert_eq!(repeated.to_string(), "reap failed");
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
    finish_manager(&manager);
}
