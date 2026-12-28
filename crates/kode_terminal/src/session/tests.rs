// @author kongweiguang

//! Backpressure accounting and supervised helper crash tests.

use super::worker::TransportSpec;
use super::{CancellationToken, TerminalSession, TerminalSessionState, WRITE_CREDIT_BYTES};
use crate::PtyTransport;
use crate::helper::PtyHelperClient;
use crate::pty_unix::{PollOutcome, UnixPtyError, classify_poll, shell_argv, validate_dimensions};
use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Checks portable PTY dimension bounds and rejects zero-sized requests.
#[test]
fn unix_pty_dimensions_accept_the_u16_range() {
    assert!(validate_dimensions(1, u16::MAX).is_ok());
    assert_eq!(
        validate_dimensions(0, 24),
        Err(UnixPtyError::InvalidDimensions)
    );
}

/// Checks shell argv quoting, defaults, and portable EAGAIN and EIO mappings.
#[test]
fn unix_pty_portable_helpers_map_commands_and_io_errors() {
    assert_eq!(
        shell_argv("sh -c 'echo two words' \"x y\"", None),
        Ok(vec!["sh", "-c", "echo two words", "x y"]
            .into_iter()
            .map(str::to_owned)
            .collect())
    );
    assert_eq!(
        shell_argv(" ", Some("/bin/zsh")),
        Ok(vec!["/bin/zsh".to_owned()])
    );
    assert_eq!(
        shell_argv("sh 'open", None),
        Err(UnixPtyError::InvalidCommand)
    );
    assert_eq!(
        UnixPtyError::from_os_error(Some(77), 77, 5),
        UnixPtyError::WouldBlock
    );
    assert_eq!(
        UnixPtyError::from_os_error(Some(5), 77, 5),
        UnixPtyError::EndOfStream
    );
}

/// Checks portable poll classification for readiness, idle, closure, and failure.
#[test]
fn unix_pty_poll_helper_classifies_nonblocking_events() {
    assert_eq!(classify_poll(1, 1, 1, 0x18, 0x20), PollOutcome::Ready);
    assert_eq!(classify_poll(0, 0, 1, 0x18, 0x20), PollOutcome::Idle);
    assert_eq!(classify_poll(1, 0x10, 1, 0x18, 0x20), PollOutcome::Closed);
    assert_eq!(classify_poll(1, 0x20, 1, 0x18, 0x20), PollOutcome::Failed);
}

#[derive(Debug, Default)]
struct MockPtyTransport {
    output: VecDeque<u8>,
    input: Vec<u8>,
    dimensions: (u16, u16),
    stopped: bool,
}

impl PtyTransport for MockPtyTransport {
    /// Copies deterministic queued output into the requested bounded buffer.
    fn read_output(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = buffer.len().min(self.output.len());
        for destination in &mut buffer[..count] {
            if let Some(value) = self.output.pop_front() {
                *destination = value;
            }
        }
        Ok(count)
    }

    /// Records accepted bytes so the test can inspect worker-facing input semantics.
    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.input.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// Records the last requested PTY dimensions.
    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.dimensions = (cols, rows);
        Ok(())
    }

    /// Records transport shutdown without interacting with the host operating system.
    fn shutdown(&mut self) -> io::Result<()> {
        self.stopped = true;
        Ok(())
    }
}

/// Shares a mock transport with a session worker while letting the test inspect accepted calls.
struct SharedMockPty(Arc<Mutex<MockPtyTransport>>);

impl std::fmt::Debug for SharedMockPty {
    /// Formats the shared mock identity without locking the test mutex.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SharedMockPty")
            .finish_non_exhaustive()
    }
}

impl PtyTransport for SharedMockPty {
    /// Forwards non-blocking output reads to the shared mock.
    fn read_output(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("mock lock poisoned"))?
            .read_output(buffer)
    }

    /// Forwards input writes to the shared mock.
    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("mock lock poisoned"))?
            .write_input(bytes)
    }

    /// Forwards resize operations to the shared mock.
    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("mock lock poisoned"))?
            .resize(cols, rows)
    }

    /// Forwards shutdown operations to the shared mock.
    fn shutdown(&mut self) -> io::Result<()> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("mock lock poisoned"))?
            .shutdown()
    }
}

/// Confirms a session drives its transport contract without host-specific I/O.
#[test]
fn session_worker_routes_input_and_resize_through_a_mock_transport() {
    let transport = Arc::new(Mutex::new(MockPtyTransport::default()));
    let session = TerminalSession::start(
        80,
        24,
        TransportSpec::InjectedPty(Box::new(SharedMockPty(Arc::clone(&transport)))),
        Arc::new(|| {}),
    )
    .expect("mock PTY session");
    session.feed_bytes(b"ping").expect("queue mock input");
    session.resize(100, 40).expect("queue mock resize");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let mock = transport.lock().expect("mock transport lock");
        if mock.input == b"ping" && mock.dimensions == (100, 40) {
            break;
        }
        drop(mock);
        assert!(
            Instant::now() < deadline,
            "mock transport did not receive commands"
        );
        std::thread::yield_now();
    }
    session.shutdown().expect("stop mock session");
    assert!(transport.lock().expect("mock transport lock").stopped);
    assert!(session.is_worker_joined());
}

/// Confirms the worker transport contract can be exercised through a deterministic mock.
#[test]
fn pty_transport_mock_covers_read_write_resize_and_shutdown() {
    let mut transport = MockPtyTransport {
        output: b"ready".iter().copied().collect(),
        ..MockPtyTransport::default()
    };
    let native: &mut dyn PtyTransport = &mut transport;
    let mut output = [0; 3];
    assert_eq!(native.read_output(&mut output).expect("mock read"), 3);
    assert_eq!(&output, b"rea");
    assert_eq!(native.write_input(b"input").expect("mock write"), 5);
    native.resize(100, 40).expect("mock resize");
    native.shutdown().expect("mock shutdown");
    assert_eq!(transport.input, b"input");
    assert_eq!(transport.dimensions, (100, 40));
    assert!(transport.stopped);
}

/// Unit-checks the multiplicative idle backoff schedule that removed the fixed 2 ms poll.
#[test]
fn idle_backoff_grows_to_max_and_resets_on_activity() {
    let mut backoff = super::worker::IdleBackoff::new();
    let min = super::worker::IDLE_MIN;
    let max = super::worker::IDLE_MAX;
    assert_eq!(backoff.interval(), min);
    backoff.grow();
    assert!(backoff.interval() > min);
    for _ in 0..16 {
        backoff.grow();
    }
    assert_eq!(backoff.interval(), max);
    backoff.reset();
    assert_eq!(backoff.interval(), min);
}

/// Counts non-blocking output reads so the test can prove the worker backs off when idle.
#[derive(Debug)]
struct CountingPty {
    reads: Arc<AtomicUsize>,
}

impl PtyTransport for CountingPty {
    fn read_output(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        self.reads.fetch_add(1, Ordering::AcqRel);
        Ok(0)
    }

    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn resize(&mut self, _cols: u16, _rows: u16) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Proves a silent PTY no longer busy-spins at the old 2 ms cadence and still shuts down cleanly.
#[test]
fn idle_worker_backs_off_polling_and_shuts_down_without_orphans() {
    let reads = Arc::new(AtomicUsize::new(0));
    let session = TerminalSession::start(
        80,
        24,
        TransportSpec::InjectedPty(Box::new(CountingPty {
            reads: Arc::clone(&reads),
        })),
        Arc::new(|| {}),
    )
    .expect("counting mock session");
    // A fixed 2 ms poll would perform ~150 reads across a 300 ms idle window; the growing
    // backoff must keep well below that while the PTY stays silent.
    std::thread::sleep(Duration::from_millis(300));
    let polls = reads.load(Ordering::Acquire);
    assert!(
        polls < 60,
        "idle worker polled {polls} times in 300 ms (expected adaptive backoff, not 2 ms spin)"
    );
    assert!(
        polls > 0,
        "worker must still poll eventually to observe new output"
    );
    session.shutdown().expect("stop counting session");
    assert!(session.is_worker_joined());
}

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
