// @author kongweiguang

//! Adaptive idle backoff schedule that replaced the fixed 2 ms worker poll loop.

use std::time::Duration;

/// Fastest idle wake used while the terminal is actively producing output or receiving input.
pub(in crate::session) const IDLE_MIN: Duration = Duration::from_millis(1);
/// Slowest idle wake used once the PTY has been silent, so a quiet shell never busy-spins.
pub(in crate::session) const IDLE_MAX: Duration = Duration::from_millis(16);

/// Multiplicative idle backoff replacing the former fixed 2 ms poll loop.
///
/// The worker starts at [`IDLE_MIN`] so the first keystroke echo is drained within a
/// millisecond, then doubles the wait up to [`IDLE_MAX`] whenever a wake finds nothing to
/// publish. Any command or decoded output resets it back to [`IDLE_MIN`], keeping interactive
/// latency snappy while cutting idle CPU wakes from ~500/s to ~60/s (and lower once settled).
#[derive(Debug)]
pub(in crate::session) struct IdleBackoff {
    interval: Duration,
}

impl IdleBackoff {
    /// Starts at the fast wake interval so the first interaction stays responsive.
    pub(in crate::session) const fn new() -> Self {
        Self { interval: IDLE_MIN }
    }

    /// Returns the current wait between idle transport polls.
    pub(in crate::session) const fn interval(&self) -> Duration {
        self.interval
    }

    /// Resets to the fast interval after input arrives or output is drained.
    pub(in crate::session) fn reset(&mut self) {
        self.interval = IDLE_MIN;
    }

    /// Doubles the idle wait, saturating at [`IDLE_MAX`], after a silent wake.
    pub(in crate::session) fn grow(&mut self) {
        let doubled = self.interval.saturating_mul(2);
        self.interval = if doubled > IDLE_MAX {
            IDLE_MAX
        } else {
            doubled
        };
    }
}
