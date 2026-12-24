// @author kongweiguang

//! Regression coverage for publishing transport faults before blocking teardown.

use super::types::{TerminalSessionLifecycle, TerminalSessionMetadata};
use super::{TerminalSessionId, TerminalSessionManager};
use crate::PtyTransport;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
struct GateState {
    read_open: bool,
    shutdown_started: bool,
    shutdown_open: bool,
}

#[derive(Debug, Default)]
struct FaultGate {
    state: Mutex<GateState>,
    changed: Condvar,
}

impl FaultGate {
    fn open_read(&self) {
        lock(&self.state).read_open = true;
        self.changed.notify_all();
    }

    fn wait_for_read(&self) {
        let mut state = lock(&self.state);
        while !state.read_open {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn open_shutdown(&self) {
        lock(&self.state).shutdown_open = true;
        self.changed.notify_all();
    }

    fn mark_shutdown_started(&self) {
        lock(&self.state).shutdown_started = true;
        self.changed.notify_all();
    }

    fn wait_for_shutdown(&self) {
        let mut state = lock(&self.state);
        while !state.shutdown_open {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn shutdown_started(&self) -> bool {
        lock(&self.state).shutdown_started
    }
}

#[derive(Debug)]
struct FaultTransport {
    gate: Arc<FaultGate>,
}

impl PtyTransport for FaultTransport {
    fn read_output(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        self.gate.wait_for_read();
        Err(io::Error::other("injected read fault"))
    }

    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn resize(&mut self, _cols: u16, _rows: u16) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&mut self) -> io::Result<()> {
        self.gate.mark_shutdown_started();
        self.gate.wait_for_shutdown();
        Ok(())
    }
}

#[test]
fn worker_fault_wakes_before_blocking_shutdown_finishes() {
    let gate = Arc::new(FaultGate::default());
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let manager = TerminalSessionManager::new(Arc::new(move || {
        wake_target.fetch_add(1, Ordering::AcqRel);
    }));
    let id = manager
        .spawn_with_transport_and_metadata(
            8,
            2,
            Box::new(FaultTransport {
                gate: Arc::clone(&gate),
            }),
            TerminalSessionMetadata::default(),
        )
        .expect("fault fixture session");
    manager.clear_wake();
    let before = wake_count.load(Ordering::Acquire);
    gate.open_read();
    assert!(wait_until(|| gate.shutdown_started()));
    assert!(failed(&manager, id));
    assert!(wake_count.load(Ordering::Acquire) > before);
    gate.open_shutdown();
    manager.shutdown_all();
    assert!(manager.wait_all_for_shutdown(Duration::from_secs(3)));
}

fn failed(manager: &TerminalSessionManager, id: TerminalSessionId) -> bool {
    manager
        .summary(id)
        .is_some_and(|summary| matches!(summary.state(), TerminalSessionLifecycle::Failed(_)))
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
