// @author kongweiguang

//! Shared byte ledger for lazily retained terminal scrollback rows.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

/// Shared tracker enforcing a byte ceiling across terminal sessions.
#[derive(Debug)]
pub struct ScrollbackBudget {
    limit_bytes: usize,
    used_bytes: AtomicUsize,
}

impl ScrollbackBudget {
    /// Creates an empty shared budget with the requested resident byte limit.
    #[must_use]
    pub const fn new(limit_bytes: usize) -> Self {
        Self {
            limit_bytes,
            used_bytes: AtomicUsize::new(0),
        }
    }

    /// Returns the configured aggregate resident byte limit.
    #[must_use]
    pub const fn limit_bytes(&self) -> usize {
        self.limit_bytes
    }

    /// Returns the currently reserved resident byte count.
    #[must_use]
    pub fn used_bytes(&self) -> usize {
        self.used_bytes.load(Ordering::Acquire)
    }

    pub(super) fn try_reserve(&self, bytes: usize) -> bool {
        let mut used = self.used_bytes.load(Ordering::Acquire);
        loop {
            let Some(next) = used.checked_add(bytes) else {
                return false;
            };
            if next > self.limit_bytes {
                return false;
            }
            match self.used_bytes.compare_exchange_weak(
                used,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => used = actual,
            }
        }
    }

    pub(super) fn release(&self, bytes: usize) {
        let _ = self
            .used_bytes
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                Some(used.saturating_sub(bytes))
            });
    }
}

/// Minimum configurable scrollback history lines (`10,000`).
pub const MIN_SCROLLBACK_LINES: usize = 10_000;
/// Maximum configurable scrollback history lines (`1,000,000`).
pub const MAX_SCROLLBACK_LINES: usize = 1_000_000;
/// Standard chunk granularity in rows (`256`).
pub const DEFAULT_CHUNK_ROWS: usize = 256;

/// Configurable chunked scrollback policy bounded by both row count and soft byte cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollbackPolicy {
    /// Maximum retained scrollback lines (`10_000..=1_000_000`).
    pub max_lines: usize,
    /// Rows grouped per allocation chunk (`256` default).
    pub chunk_rows: usize,
    /// Soft memory cap enforced across retained chunks.
    pub max_memory_bytes: u64,
}

impl Default for ScrollbackPolicy {
    fn default() -> Self {
        Self::clamped(MIN_SCROLLBACK_LINES, 64 * 1024 * 1024)
    }
}

impl ScrollbackPolicy {
    /// Builds a validated policy clamping `max_lines` into `10_000..=1_000_000`.
    #[must_use]
    pub const fn clamped(max_lines: usize, max_memory_bytes: u64) -> Self {
        let lines = if max_lines < MIN_SCROLLBACK_LINES {
            MIN_SCROLLBACK_LINES
        } else if max_lines > MAX_SCROLLBACK_LINES {
            MAX_SCROLLBACK_LINES
        } else {
            max_lines
        };
        Self {
            max_lines: lines,
            chunk_rows: DEFAULT_CHUNK_ROWS,
            max_memory_bytes,
        }
    }

    /// Returns the maximum chunk count needed for `max_lines`.
    #[must_use]
    pub const fn max_chunks(self) -> usize {
        self.max_lines.div_ceil(self.chunk_rows)
    }
}

/// Returns the process-wide 64 MiB budget used by ordinary terminal grids.
pub fn global_scrollback_budget() -> Arc<ScrollbackBudget> {
    static BUDGET: OnceLock<Arc<ScrollbackBudget>> = OnceLock::new();
    Arc::clone(BUDGET.get_or_init(|| Arc::new(ScrollbackBudget::new(64 * 1024 * 1024))))
}
