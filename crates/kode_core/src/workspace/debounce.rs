// @author kongweiguang

//! Small time-based coalescing boundary for filesystem notifications.

use std::time::Duration;

use super::FsChangeEvent;

/// Buffers filesystem events until a quiet interval has elapsed.
#[derive(Clone, Debug)]
pub struct FsChangeDebouncer {
    quiet_period: Duration,
    last_event_at: Option<Duration>,
    pending: Vec<FsChangeEvent>,
}

impl FsChangeDebouncer {
    /// Creates a debouncer using a monotonic elapsed-time clock supplied by the caller.
    #[must_use]
    pub fn new(quiet_period: Duration) -> Self {
        Self {
            quiet_period,
            last_event_at: None,
            pending: Vec::new(),
        }
    }

    /// Adds one notification and restarts the quiet interval.
    pub fn push(&mut self, event: FsChangeEvent, now: Duration) {
        self.pending.push(event);
        self.last_event_at = Some(now);
    }

    /// Returns the accumulated batch after the configured quiet interval.
    pub fn take_ready(&mut self, now: Duration) -> Option<Vec<FsChangeEvent>> {
        let last_event_at = self.last_event_at?;
        if now.checked_sub(last_event_at)? < self.quiet_period {
            return None;
        }
        self.last_event_at = None;
        Some(std::mem::take(&mut self.pending))
    }

    /// Returns the number of buffered notifications.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::FsChangeDebouncer;
    use crate::workspace::FsChangeEvent;
    use std::time::Duration;

    /// Delays a burst until one full quiet period has elapsed.
    #[test]
    fn emits_one_batch_after_quiet_period() {
        let mut debouncer = FsChangeDebouncer::new(Duration::from_millis(20));
        debouncer.push(FsChangeEvent::Created("a.rs".to_owned()), Duration::ZERO);
        debouncer.push(
            FsChangeEvent::Modified("a.rs".to_owned()),
            Duration::from_millis(10),
        );
        assert!(debouncer.take_ready(Duration::from_millis(29)).is_none());
        assert_eq!(debouncer.pending_len(), 2);
        let batch = debouncer.take_ready(Duration::from_millis(30));
        assert_eq!(batch.map(|events| events.len()), Some(2));
    }
}
