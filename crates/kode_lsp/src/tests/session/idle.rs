// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests proving the session dispatcher parks instead of polling every 10ms.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::{JsonRpcMessage, LspError, LspSession, LspTransport};

/// Transport that blocks on an internal wake channel and records each receive request.
#[derive(Debug)]
struct ProbeTransport {
    receives: AtomicU64,
    timeouts: Mutex<Vec<Duration>>,
    wake_tx: SyncSender<()>,
    wake_rx: Mutex<Receiver<()>>,
    disconnected: bool,
}

impl ProbeTransport {
    /// Builds a transport that either blocks on wakes or reports an immediate disconnect.
    fn new(disconnected: bool) -> Arc<Self> {
        let (wake_tx, wake_rx) = mpsc::sync_channel(4);
        Arc::new(Self {
            receives: AtomicU64::new(0),
            timeouts: Mutex::new(Vec::new()),
            wake_tx,
            wake_rx: Mutex::new(wake_rx),
            disconnected,
        })
    }

    /// Returns how many `receive` calls have been observed.
    fn receives(&self) -> u64 {
        self.receives.load(Ordering::Acquire)
    }

    /// Returns the requested receive timeouts in call order.
    fn timeouts(&self) -> Vec<Duration> {
        self.timeouts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl LspTransport for ProbeTransport {
    /// Accepts outgoing traffic without a real peer.
    fn send(&self, _message: &JsonRpcMessage) -> Result<(), LspError> {
        Ok(())
    }

    /// Blocks up to `timeout` or until a wake sentinel is delivered.
    fn receive(&self, timeout: Duration) -> Result<Option<JsonRpcMessage>, LspError> {
        self.receives.fetch_add(1, Ordering::AcqRel);
        self.timeouts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(timeout);
        if self.disconnected {
            return Err(LspError::Disconnected);
        }
        let receiver = self
            .wake_rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match receiver.recv_timeout(timeout) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(LspError::Disconnected),
        }
    }

    /// Interrupts a blocking `receive` so the dispatcher can re-check its state.
    fn wake(&self) {
        let _ = self.wake_tx.try_send(());
    }

    /// Wakes the dispatcher during teardown.
    fn shutdown(&self) {
        let _ = self.wake_tx.try_send(());
    }
}

/// A connected but idle session must block on the transport instead of polling every 10ms.
#[test]
fn idle_connected_session_parks_without_busy_poll() {
    let transport = ProbeTransport::new(false);
    let session = LspSession::new(transport.clone()).unwrap_or_else(|e| panic!("{e:?}"));
    std::thread::sleep(Duration::from_millis(150));
    let wakes = session.dispatch_wake_count();
    assert!(
        wakes <= 2,
        "idle dispatcher woke {wakes} times in 150ms (10ms busy-spin regression)"
    );
    assert!(
        transport.receives() <= 1,
        "idle session performed {} transport receives",
        transport.receives()
    );
    let first = transport.timeouts().first().copied();
    assert!(
        first.is_some_and(|timeout| timeout >= Duration::from_secs(60)),
        "idle receive should use a long park timeout, got {first:?}"
    );
}

/// A disconnected session must park on the wake channel instead of sleeping in a loop.
#[test]
fn disconnected_session_parks_and_wakes_on_restart() {
    let transport = ProbeTransport::new(true);
    let session = LspSession::new(transport.clone()).unwrap_or_else(|e| panic!("{e:?}"));
    std::thread::sleep(Duration::from_millis(150));
    let wakes = session.dispatch_wake_count();
    assert!(
        wakes <= 3,
        "disconnected dispatcher iterated {wakes} times in 150ms"
    );
    assert_eq!(transport.receives(), 1, "disconnect must be observed once");

    let replacement = ProbeTransport::new(false);
    session
        .restart(replacement.clone())
        .unwrap_or_else(|e| panic!("{e:?}"));
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        replacement.receives() >= 1,
        "restart must wake the parked dispatcher onto the new transport"
    );
}
