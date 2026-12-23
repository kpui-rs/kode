// @author kongweiguang
#![deny(unsafe_code)]

//! Extension session lifecycle, quotas, and retained last-valid snapshots.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Frozen host quotas for one extension session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionQuotas {
    /// Maximum serialized request or response size in bytes.
    pub rpc_bytes: usize,
    /// Maximum simultaneous in-flight requests.
    pub in_flight: usize,
    /// Maximum bytes returned by one document read.
    pub read_bytes: usize,
    /// Maximum decorations for one document.
    pub decorations_per_document: usize,
    /// Maximum diagnostics for one document.
    pub diagnostics_per_document: usize,
    /// Maximum panels owned by one extension.
    pub panels: usize,
    /// Soft resident memory target in bytes.
    pub soft_memory_bytes: usize,
    /// Heartbeat deadline in milliseconds.
    pub heartbeat_timeout_ms: u64,
    /// Restart count allowed in the following restart window.
    pub restarts_per_window: usize,
    /// Duration of the restart window in seconds.
    pub restart_window_secs: u64,
}

impl Default for ExtensionQuotas {
    /// Returns the exact KH-01 defaults from the frozen extension contract.
    fn default() -> Self {
        Self {
            rpc_bytes: 1024 * 1024,
            in_flight: 64,
            read_bytes: 256 * 1024,
            decorations_per_document: 10_000,
            diagnostics_per_document: 5_000,
            panels: 8,
            soft_memory_bytes: 128 * 1024 * 1024,
            heartbeat_timeout_ms: 5_000,
            restarts_per_window: 3,
            restart_window_secs: 60,
        }
    }
}

/// Runtime state of one extension generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionSessionState {
    /// The extension may receive requests and publish results.
    Active,
    /// The host has isolated the extension and rejects new effects.
    Isolated,
    /// The extension failed; the last valid snapshot remains available.
    Faulted,
}

/// Session failure when restarting or checking its lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionSessionError {
    /// The sliding restart limit has been exhausted.
    RestartLimit,
    /// The generation counter cannot advance without wrapping.
    GenerationExhausted,
}

/// One extension runtime generation with heartbeat and last-valid snapshot retention.
#[derive(Debug)]
pub struct ExtensionSession {
    generation: u32,
    state: ExtensionSessionState,
    quotas: ExtensionQuotas,
    last_heartbeat: Instant,
    last_valid_snapshot: Option<Arc<[u8]>>,
    restart_times: VecDeque<Instant>,
}

impl Default for ExtensionSession {
    /// Starts a generation-one session with the frozen default quotas.
    fn default() -> Self {
        Self::new(1, Instant::now())
    }
}

impl ExtensionSession {
    /// Creates a session at a nonzero generation and supplied monotonic time.
    #[must_use]
    pub fn new(generation: u32, now: Instant) -> Self {
        Self {
            generation: generation.max(1),
            state: ExtensionSessionState::Active,
            quotas: ExtensionQuotas::default(),
            last_heartbeat: now,
            last_valid_snapshot: None,
            restart_times: VecDeque::new(),
        }
    }

    /// Returns the current nonzero runtime generation.
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }

    /// Returns the current fault and isolation state.
    #[must_use]
    pub const fn state(&self) -> ExtensionSessionState {
        self.state
    }

    /// Returns the immutable host quota set.
    #[must_use]
    pub const fn quotas(&self) -> ExtensionQuotas {
        self.quotas
    }

    /// Stores the last fully validated snapshot for safe rendering after a fault.
    pub fn retain_valid_snapshot(&mut self, bytes: Arc<[u8]>) {
        self.last_valid_snapshot = Some(bytes);
    }

    /// Returns the most recent fully validated snapshot, if one was committed.
    #[must_use]
    pub fn last_valid_snapshot(&self) -> Option<&Arc<[u8]>> {
        self.last_valid_snapshot.as_ref()
    }

    /// Records a successful heartbeat at the supplied monotonic time.
    pub fn heartbeat(&mut self, now: Instant) {
        self.last_heartbeat = now;
    }

    /// Checks the frozen heartbeat deadline without treating a future instant as expired.
    #[must_use]
    pub fn heartbeat_expired(&self, now: Instant) -> bool {
        now.checked_duration_since(self.last_heartbeat)
            .is_some_and(|elapsed| {
                elapsed > Duration::from_millis(self.quotas.heartbeat_timeout_ms)
            })
    }

    /// Marks the generation faulted while keeping its last valid snapshot available.
    pub fn fault(&mut self) {
        self.state = ExtensionSessionState::Faulted;
    }

    /// Isolates the generation from further host effects while retaining its snapshot.
    pub fn isolate(&mut self) {
        self.state = ExtensionSessionState::Isolated;
    }

    /// Starts a new generation when the three-per-minute restart quota permits it.
    pub fn restart(&mut self, now: Instant) -> Result<u32, ExtensionSessionError> {
        while self.restart_times.front().is_some_and(|time| {
            now.checked_duration_since(*time).is_some_and(|elapsed| {
                elapsed >= Duration::from_secs(self.quotas.restart_window_secs)
            })
        }) {
            self.restart_times.pop_front();
        }
        if self.restart_times.len() >= self.quotas.restarts_per_window {
            return Err(ExtensionSessionError::RestartLimit);
        }
        let next = self
            .generation
            .checked_add(1)
            .ok_or(ExtensionSessionError::GenerationExhausted)?;
        self.restart_times.push_back(now);
        self.generation = next;
        self.state = ExtensionSessionState::Active;
        self.last_heartbeat = now;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms exact quota defaults and retained snapshot behavior across faults.
    #[test]
    fn session_defaults_and_fault_retention_are_frozen() {
        let start = Instant::now();
        let mut session = ExtensionSession::new(1, start);
        let quotas = session.quotas();
        assert_eq!(quotas.rpc_bytes, 1024 * 1024);
        assert_eq!(quotas.in_flight, 64);
        assert_eq!(quotas.read_bytes, 256 * 1024);
        assert_eq!(quotas.decorations_per_document, 10_000);
        assert_eq!(quotas.diagnostics_per_document, 5_000);
        assert_eq!(quotas.panels, 8);
        assert_eq!(quotas.soft_memory_bytes, 128 * 1024 * 1024);
        assert_eq!(quotas.heartbeat_timeout_ms, 5_000);
        assert_eq!(quotas.restarts_per_window, 3);
        assert_eq!(quotas.restart_window_secs, 60);
        let snapshot: Arc<[u8]> = Arc::from([1_u8, 2, 3]);
        session.retain_valid_snapshot(Arc::clone(&snapshot));
        session.fault();
        assert_eq!(session.state(), ExtensionSessionState::Faulted);
        assert_eq!(session.last_valid_snapshot(), Some(&snapshot));
        assert!(session.heartbeat_expired(start + Duration::from_secs(6)));
    }
}
