// @author kongweiguang

//! Quiet-period coalescing with bounded latency and explicit overflow rescan signals.

use std::time::Duration;

use super::FsChangeEvent;

/// Default quiet interval used by the workspace watcher.
pub const DEFAULT_QUIET_PERIOD: Duration = Duration::from_millis(100);

/// Default maximum delay from the first pending event to publication.
pub const DEFAULT_MAX_LATENCY: Duration = Duration::from_millis(500);

/// Maximum retained notifications before a full rescan replaces incremental delivery.
pub const MAX_PENDING_EVENTS: usize = 4_096;

/// Typed debouncer output; overflow cannot be mistaken for an empty incremental batch.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FsBatch {
    /// Incremental notifications accumulated during the debounce window.
    Events(Vec<FsChangeEvent>),
    /// Event retention was exceeded and the watcher must rescan the full workspace.
    OverflowFullRescan,
}

impl FsBatch {
    /// Returns incremental events, or `None` for a full-rescan request.
    #[must_use]
    pub fn events(&self) -> Option<&[FsChangeEvent]> {
        match self {
            Self::Events(events) => Some(events),
            Self::OverflowFullRescan => None,
        }
    }

    /// Returns whether the watcher must perform a full rescan.
    #[must_use]
    pub const fn is_overflow_full_rescan(&self) -> bool {
        matches!(self, Self::OverflowFullRescan)
    }
}

/// Buffers filesystem events using caller-supplied monotonic timestamps.
#[derive(Clone, Debug)]
pub struct FsChangeDebouncer {
    quiet_period: Duration,
    max_latency: Option<Duration>,
    event_cap: usize,
    first_event_at: Option<Duration>,
    last_event_at: Option<Duration>,
    pending: Vec<FsChangeEvent>,
    overflowed: bool,
}

impl Default for FsChangeDebouncer {
    /// Creates the production 100 ms quiet / 500 ms maximum-latency configuration.
    fn default() -> Self {
        Self::new(DEFAULT_QUIET_PERIOD)
    }
}

impl FsChangeDebouncer {
    /// Creates a bounded debouncer while preserving the original constructor and quiet period.
    ///
    /// The standard maximum latency never shortens a caller's longer quiet period.
    #[must_use]
    pub fn new(quiet_period: Duration) -> Self {
        Self {
            quiet_period,
            max_latency: Some(DEFAULT_MAX_LATENCY.max(quiet_period)),
            event_cap: MAX_PENDING_EVENTS,
            first_event_at: None,
            last_event_at: None,
            pending: Vec::new(),
            overflowed: false,
        }
    }

    /// Enables maximum latency and the default event cap while retaining the quiet period.
    #[must_use]
    pub fn with_max_latency(mut self, max_latency: Duration) -> Self {
        self.max_latency = Some(max_latency);
        self
    }

    /// Overrides the event cap; zero is clamped to one to keep overflow representable.
    #[must_use]
    pub fn with_event_cap(mut self, event_cap: usize) -> Self {
        self.event_cap = event_cap.max(1);
        self
    }

    /// Adds one notification, restarting quiet time but never restarting maximum latency.
    pub fn push(&mut self, event: FsChangeEvent, now: Duration) {
        if self.overflowed {
            return;
        }
        if self.pending.len() >= self.event_cap {
            self.pending.clear();
            self.overflowed = true;
            return;
        }
        if self.pending.is_empty() {
            self.first_event_at = Some(now);
        }
        self.pending.push(event);
        self.last_event_at = Some(now);
    }

    /// Returns a typed batch after quiet, maximum latency, or immediate overflow.
    pub fn take_batch(&mut self, now: Duration) -> Option<FsBatch> {
        if self.overflowed {
            self.reset();
            return Some(FsBatch::OverflowFullRescan);
        }
        if !self.is_ready(now) {
            return None;
        }
        self.last_event_at = None;
        self.first_event_at = None;
        Some(FsBatch::Events(std::mem::take(&mut self.pending)))
    }

    /// Retains the original vector-returning API for incremental legacy callers.
    ///
    /// Overflow returns `None` and leaves `needs_full_rescan` set; use `take_batch` to collect
    /// the explicit rescan request instead of mistaking overflow for an empty incremental batch.
    pub fn take_ready(&mut self, now: Duration) -> Option<Vec<FsChangeEvent>> {
        if self.overflowed {
            return None;
        }
        match self.take_batch(now) {
            Some(FsBatch::Events(events)) => Some(events),
            Some(FsBatch::OverflowFullRescan) | None => None,
        }
    }

    /// Returns the number of currently buffered incremental notifications.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Returns whether an overflow full rescan is waiting for collection.
    #[must_use]
    pub const fn needs_full_rescan(&self) -> bool {
        self.overflowed
    }

    /// Checks both quiet and first-event maximum-latency deadlines without mutating state.
    fn is_ready(&self, now: Duration) -> bool {
        let quiet_ready = self
            .last_event_at
            .and_then(|last| now.checked_sub(last))
            .is_some_and(|elapsed| elapsed >= self.quiet_period);
        let maximum_ready = match (self.max_latency, self.first_event_at) {
            (Some(maximum), Some(first)) => now
                .checked_sub(first)
                .is_some_and(|elapsed| elapsed >= maximum),
            _ => false,
        };
        quiet_ready || maximum_ready
    }

    /// Clears all timing and overflow state after a full-rescan request.
    fn reset(&mut self) {
        self.first_event_at = None;
        self.last_event_at = None;
        self.pending.clear();
        self.overflowed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_MAX_LATENCY, DEFAULT_QUIET_PERIOD, FsBatch, FsChangeDebouncer, MAX_PENDING_EVENTS,
    };
    use crate::workspace::FsChangeEvent;
    use std::time::Duration;

    /// Preserves the original quiet-only constructor and vector-returning behavior.
    #[test]
    fn emits_one_batch_after_quiet_period() {
        let mut debouncer = FsChangeDebouncer::new(Duration::from_millis(20));
        debouncer.push(FsChangeEvent::Created("a.rs".to_string()), Duration::ZERO);
        debouncer.push(
            FsChangeEvent::Modified("a.rs".to_string()),
            Duration::from_millis(10),
        );
        assert!(debouncer.take_ready(Duration::from_millis(29)).is_none());
        assert_eq!(debouncer.pending_len(), 2);
        let batch = debouncer.take_ready(Duration::from_millis(30));
        assert_eq!(batch.map(|events| events.len()), Some(2));
    }

    /// Uses the exact production 100 ms quiet default.
    #[test]
    fn default_emits_after_one_hundred_milliseconds_quiet() {
        let mut debouncer = FsChangeDebouncer::default();
        debouncer.push(FsChangeEvent::Created("a.rs".to_string()), Duration::ZERO);
        assert!(debouncer.take_batch(Duration::from_millis(99)).is_none());
        assert!(debouncer.take_batch(DEFAULT_QUIET_PERIOD).is_some());
    }

    /// Proves continuous churn cannot postpone the 500 ms first-event deadline forever.
    #[test]
    fn continuous_churn_flushes_at_maximum_latency() {
        let mut debouncer = FsChangeDebouncer::new(DEFAULT_QUIET_PERIOD);
        for millis in (0..500).step_by(50) {
            let now = Duration::from_millis(millis);
            debouncer.push(FsChangeEvent::Modified("a.rs".to_string()), now);
            assert!(debouncer.take_batch(now).is_none());
        }
        assert!(debouncer.take_batch(Duration::from_millis(499)).is_none());
        let batch = debouncer.take_batch(DEFAULT_MAX_LATENCY);
        assert_eq!(
            batch.and_then(|batch| batch.events().map(<[FsChangeEvent]>::len)),
            Some(10)
        );
    }

    /// Escalates immediately above the configured cap and resets after full-rescan collection.
    #[test]
    fn overflow_emits_full_rescan_instead_of_partial_events() {
        let mut debouncer = FsChangeDebouncer::new(DEFAULT_QUIET_PERIOD)
            .with_max_latency(DEFAULT_MAX_LATENCY)
            .with_event_cap(2);
        for index in 0..3 {
            debouncer.push(FsChangeEvent::Created(index.to_string()), Duration::ZERO);
        }
        assert!(debouncer.needs_full_rescan());
        assert_eq!(debouncer.pending_len(), 0);
        assert_eq!(
            debouncer.take_batch(Duration::ZERO),
            Some(FsBatch::OverflowFullRescan)
        );
        assert!(!debouncer.needs_full_rescan());
    }

    /// Keeps overflow visible through the legacy API instead of returning an empty batch.
    #[test]
    fn legacy_api_leaves_overflow_pending_for_typed_collection() {
        let mut debouncer = FsChangeDebouncer::default().with_event_cap(1);
        debouncer.push(FsChangeEvent::Created("a".to_string()), Duration::ZERO);
        debouncer.push(FsChangeEvent::Created("b".to_string()), Duration::ZERO);
        assert!(debouncer.take_ready(Duration::ZERO).is_none());
        assert!(debouncer.needs_full_rescan());
        assert_eq!(
            debouncer.take_batch(Duration::ZERO),
            Some(FsBatch::OverflowFullRescan)
        );
    }

    /// Exercises the actual production cap rather than only a reduced test cap.
    #[test]
    fn production_cap_also_escalates() {
        let mut debouncer = FsChangeDebouncer::default();
        for index in 0..=MAX_PENDING_EVENTS {
            debouncer.push(FsChangeEvent::Created(index.to_string()), Duration::ZERO);
        }
        assert_eq!(
            debouncer.take_batch(Duration::ZERO),
            Some(FsBatch::OverflowFullRescan)
        );
    }
}
