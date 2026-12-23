// @author kongweiguang

//! Backpressure accounting and supervised helper crash tests.

use super::worker::TransportSpec;
use super::{CancellationToken, TerminalSession, TerminalSessionState, WRITE_CREDIT_BYTES};
use crate::helper::PtyHelperClient;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[test]
fn large_paste_is_chunked_acked_and_cancellable_without_dropped_bytes() {
    let session = TerminalSession::start(
        80,
        24,
        TransportSpec::LoopbackDelayed(Duration::from_millis(2)),
        Arc::new(|| {}),
    )
    .expect("delayed loopback session");
    let paste = vec![b'P'; 1024 * 1024];
    let peak_credit = AtomicUsize::new(0);
    let started = Instant::now();
    let complete = session.write_paste_observed(&paste, &CancellationToken::new(), |_| {
        peak_credit.fetch_max(session.inner.credit.in_flight(), Ordering::AcqRel);
    });
    assert_eq!(complete.queued_bytes, paste.len());
    assert_eq!(complete.acked_bytes, paste.len());
    assert_eq!(complete.cancelled_bytes, 0);
    assert_eq!(complete.failed_bytes, 0);
    assert!(peak_credit.load(Ordering::Acquire) <= WRITE_CREDIT_BYTES);
    assert!(started.elapsed() >= Duration::from_millis(10));

    let token = CancellationToken::new();
    let partial = vec![b'C'; 1024 * 1024];
    let cancelled = session.write_paste_observed(&partial, &token, |queued| {
        if queued >= 3 * 64 * 1024 {
            token.cancel();
        }
    });
    assert_eq!(cancelled.queued_bytes, 3 * 64 * 1024);
    assert_eq!(cancelled.acked_bytes, cancelled.queued_bytes);
    assert_eq!(
        cancelled.cancelled_bytes,
        partial.len() - cancelled.queued_bytes
    );
    assert_eq!(cancelled.failed_bytes, 0);
    session.shutdown().expect("stop delayed session");
}

#[test]
fn helper_crash_faults_only_its_session_and_reaps_the_child() {
    let client = PtyHelperClient::spawn_crashing_for_test().expect("crash fixture process");
    let session = TerminalSession::start(
        80,
        24,
        TransportSpec::InjectedHelper(client),
        Arc::new(|| {}),
    )
    .expect("session starts before helper exits");
    let deadline = Instant::now() + Duration::from_secs(2);
    while session.state() == TerminalSessionState::Running && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert_eq!(session.state(), TerminalSessionState::Faulted);
    session.shutdown().expect("reap helper session");
    assert!(session.is_worker_joined());
    assert_eq!(session.state(), TerminalSessionState::Faulted);
}
