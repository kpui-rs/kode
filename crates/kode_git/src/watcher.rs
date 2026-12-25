// @author kongweiguang
#![deny(unsafe_code)]

//! Watcher coalescing cadence, degraded 5s fallback policy, and `git_auto_refresh` gating.

use std::time::{Duration, Instant};

/// File/metadata event coalescing window for `StatusRead` (`350ms`).
pub const WATCH_COALESCE_MS: u64 = 350;
/// Reload coalescing window for `Git Log` (`300ms`).
pub const LOG_RELOAD_COALESCE_MS: u64 = 300;
/// Fallback status polling cadence when OS watcher is unavailable or overflowed (`5s`).
pub const STATUS_RECHECK_MS: u64 = 5_000;
/// Batch ceiling for collapsed directory summaries / `cat-file --batch-check`.
pub const SUMMARY_BATCH: usize = 32;

/// Current health state of the OS filesystem watcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatcherHealth {
    /// OS notifications are active; zero background polling wakeups are emitted.
    Healthy,
    /// Watcher failed or overflowed; falls back to `STATUS_RECHECK_MS` (`5s`) polling.
    Degraded {
        /// Diagnostic reason shown in the `Console` banner.
        reason: String,
    },
}

/// Coalesced refresh intents produced when debounce windows elapse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchActions {
    /// Trigger one single-flight `StatusRead` refresh.
    pub refresh_status: bool,
    /// Trigger one debounced `Git Log` reload.
    pub reload_log: bool,
}

/// Coalesces `git_dir` / `common_dir` / worktree events with zero idle polling when healthy.
#[derive(Clone, Debug)]
pub struct WatchCoalescer {
    enabled: bool,
    health: WatcherHealth,
    status_dirty_since: Option<Instant>,
    log_dirty_since: Option<Instant>,
    last_recheck: Option<Instant>,
}

impl Default for WatchCoalescer {
    fn default() -> Self {
        Self::new(true)
    }
}

impl WatchCoalescer {
    /// Creates a new coalescer gated by `enabled` (`git_auto_refresh`).
    #[must_use]
    pub const fn new(enabled: bool) -> Self {
        Self {
            enabled,
            health: WatcherHealth::Healthy,
            status_dirty_since: None,
            log_dirty_since: None,
            last_recheck: None,
        }
    }

    /// Enables or disables automatic background refresh (`git_auto_refresh`).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.status_dirty_since = None;
            self.log_dirty_since = None;
        }
    }

    /// Returns whether automatic refresh is currently enabled.
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Transitions watcher health (`Healthy` vs `Degraded`).
    pub fn set_health(&mut self, health: WatcherHealth) {
        self.health = health;
    }

    /// Returns the current watcher health.
    #[must_use]
    pub const fn health(&self) -> &WatcherHealth {
        &self.health
    }

    /// Records a filesystem or metadata change event.
    pub fn notify_change(&mut self, now: Instant, affects_log: bool) {
        if !self.enabled {
            return;
        }
        if self.status_dirty_since.is_none() {
            self.status_dirty_since = Some(now);
        }
        if affects_log && self.log_dirty_since.is_none() {
            self.log_dirty_since = Some(now);
        }
    }

    /// Evaluates elapsed debounce timers and degraded-only `5s` fallback rechecks.
    ///
    /// When `WatcherHealth::Healthy` and no events are pending, returns `WatchActions::default()`
    /// with zero polling wakeups.
    pub fn poll_due(&mut self, now: Instant) -> WatchActions {
        if !self.enabled {
            return WatchActions::default();
        }
        let mut actions = WatchActions::default();
        if let Some(since) = self.status_dirty_since
            && now.saturating_duration_since(since) >= Duration::from_millis(WATCH_COALESCE_MS)
        {
            self.status_dirty_since = None;
            self.last_recheck = Some(now);
            actions.refresh_status = true;
        }
        if let Some(since) = self.log_dirty_since
            && now.saturating_duration_since(since) >= Duration::from_millis(LOG_RELOAD_COALESCE_MS)
        {
            self.log_dirty_since = None;
            actions.reload_log = true;
        }
        if !actions.refresh_status && matches!(self.health, WatcherHealth::Degraded { .. }) {
            let due = self.last_recheck.is_none_or(|last| {
                now.saturating_duration_since(last) >= Duration::from_millis(STATUS_RECHECK_MS)
            });
            if due {
                self.last_recheck = Some(now);
                actions.refresh_status = true;
            }
        }
        actions
    }
}
