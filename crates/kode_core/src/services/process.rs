// @author kongweiguang
#![deny(unsafe_code)]

//! Process supervision contract and frozen restart and heartbeat policy.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Stable host-local handle for a supervised helper process.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProcessHandle(u64);

impl ProcessHandle {
    /// Creates a handle returned by the process host.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the host-local numeric handle.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Safe-to-transport process launch description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessSpec {
    /// Resolved executable path.
    pub executable: String,
    /// Separate arguments; the supervisor must not implicitly invoke a shell.
    pub arguments: Vec<String>,
}

/// Frozen process restart and heartbeat limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessPolicy {
    restart_limit: usize,
    restart_window: Duration,
    heartbeat_timeout: Duration,
}

impl Default for ProcessPolicy {
    /// Creates the KH-01 policy of three restarts per minute and a five-second heartbeat.
    fn default() -> Self {
        Self {
            restart_limit: 3,
            restart_window: Duration::from_secs(60),
            heartbeat_timeout: Duration::from_secs(5),
        }
    }
}

impl ProcessPolicy {
    /// Returns the maximum restarts allowed in one sliding window.
    #[must_use]
    pub const fn restart_limit(self) -> usize {
        self.restart_limit
    }

    /// Returns the sliding restart window length.
    #[must_use]
    pub const fn restart_window(self) -> Duration {
        self.restart_window
    }

    /// Returns the maximum time allowed between heartbeats.
    #[must_use]
    pub const fn heartbeat_timeout(self) -> Duration {
        self.heartbeat_timeout
    }
}

/// Sliding restart counter used before a helper process is relaunched.
#[derive(Clone, Debug)]
pub struct RestartBudget {
    policy: ProcessPolicy,
    attempts: VecDeque<Instant>,
}

impl Default for RestartBudget {
    /// Creates a restart counter using the frozen default policy.
    fn default() -> Self {
        Self::new(ProcessPolicy::default())
    }
}

impl RestartBudget {
    /// Creates a restart counter for a specific host policy.
    #[must_use]
    pub fn new(policy: ProcessPolicy) -> Self {
        Self {
            policy,
            attempts: VecDeque::new(),
        }
    }

    /// Records one restart when fewer than the policy limit remain in the active window.
    pub fn record_restart(&mut self, now: Instant) -> bool {
        while self.attempts.front().is_some_and(|time| {
            now.checked_duration_since(*time)
                .is_some_and(|elapsed| elapsed >= self.policy.restart_window)
        }) {
            self.attempts.pop_front();
        }
        if self.attempts.len() >= self.policy.restart_limit {
            return false;
        }
        self.attempts.push_back(now);
        true
    }
}

/// Failure reported by a process supervisor implementation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessError {
    /// Host policy rejected the requested executable or arguments.
    PolicyRejected,
    /// The operating system could not start, stop, or inspect the process.
    HostFailure,
    /// The requested handle is no longer active.
    UnknownHandle,
}

/// Host boundary for helper processes; implementations must enforce the returned limits on every restart and heartbeat deadline.
pub trait ProcessSupervisor: core::fmt::Debug + Send + Sync {
    /// Returns the enforceable restart and heartbeat policy.
    fn policy(&self) -> ProcessPolicy;

    /// Starts an executable under host-applied resource and isolation policy.
    fn start(&self, spec: &ProcessSpec) -> Result<ProcessHandle, ProcessError>;

    /// Restarts a supervised helper after the caller consumes one restart-budget slot.
    fn restart(
        &self,
        handle: ProcessHandle,
        spec: &ProcessSpec,
    ) -> Result<ProcessHandle, ProcessError>;

    /// Terminates one process and waits for its host handle to become inactive.
    fn terminate(&self, handle: ProcessHandle) -> Result<(), ProcessError>;

    /// Reports time since the last process heartbeat, if the handle is active.
    fn heartbeat_age(&self, handle: ProcessHandle) -> Result<Duration, ProcessError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms the frozen restart cap and heartbeat timeout values.
    #[test]
    fn process_policy_has_restart_and_heartbeat_limits() {
        let policy = ProcessPolicy::default();
        assert_eq!(policy.restart_limit(), 3);
        assert_eq!(policy.restart_window(), Duration::from_secs(60));
        assert_eq!(policy.heartbeat_timeout(), Duration::from_secs(5));
        let now = Instant::now();
        let mut budget = RestartBudget::default();
        assert!(budget.record_restart(now));
        assert!(budget.record_restart(now + Duration::from_secs(1)));
        assert!(budget.record_restart(now + Duration::from_secs(2)));
        assert!(!budget.record_restart(now + Duration::from_secs(3)));
    }
}
