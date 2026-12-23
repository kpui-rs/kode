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

/// Returns the process-wide 64 MiB budget used by ordinary terminal grids.
pub fn global_scrollback_budget() -> Arc<ScrollbackBudget> {
    static BUDGET: OnceLock<Arc<ScrollbackBudget>> = OnceLock::new();
    Arc::clone(BUDGET.get_or_init(|| Arc::new(ScrollbackBudget::new(64 * 1024 * 1024))))
}
