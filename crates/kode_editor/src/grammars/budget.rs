// @author kongweiguang

//! Process-wide compile concurrency and compiled-grammar cache accounting.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::model::{GrammarError, MAX_CONCURRENT_COMPILATIONS, MAX_WORKSPACE_GRAMMAR_CACHE_BYTES};

static WORKSPACE_BYTES: AtomicUsize = AtomicUsize::new(0);
static GLOBAL_COMPILATIONS: CompilationLimiter = CompilationLimiter::new();

/// Returns the current conservative workspace grammar-cache charge.
#[must_use]
pub fn workspace_cache_bytes() -> usize {
    WORKSPACE_BYTES.load(Ordering::Acquire)
}

/// Reserves workspace budget before compilation so concurrent candidates count against the cap.
#[derive(Debug)]
pub(super) struct BudgetLease {
    bytes: usize,
}

impl BudgetLease {
    /// Atomically reserves bytes while preserving the hard global workspace ceiling.
    pub(super) fn reserve(bytes: usize) -> Result<Self, GrammarError> {
        let mut used = WORKSPACE_BYTES.load(Ordering::Acquire);
        loop {
            let Some(next) = used.checked_add(bytes) else {
                return Err(GrammarError::WorkspaceBudgetExceeded {
                    used,
                    requested: bytes,
                    limit: MAX_WORKSPACE_GRAMMAR_CACHE_BYTES,
                });
            };
            if next > MAX_WORKSPACE_GRAMMAR_CACHE_BYTES {
                return Err(GrammarError::WorkspaceBudgetExceeded {
                    used,
                    requested: bytes,
                    limit: MAX_WORKSPACE_GRAMMAR_CACHE_BYTES,
                });
            }
            match WORKSPACE_BYTES.compare_exchange_weak(
                used,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(Self { bytes }),
                Err(actual) => used = actual,
            }
        }
    }

    /// Adjusts a live reservation as per-mode NFAs become known without crossing the global cap.
    pub(super) fn resize_to(&mut self, target: usize) -> Result<(), GrammarError> {
        if target <= self.bytes {
            WORKSPACE_BYTES.fetch_sub(self.bytes.saturating_sub(target), Ordering::AcqRel);
            self.bytes = target;
            return Ok(());
        }
        let requested = target.saturating_sub(self.bytes);
        let mut used = WORKSPACE_BYTES.load(Ordering::Acquire);
        loop {
            let Some(next) = used.checked_add(requested) else {
                return Err(GrammarError::WorkspaceBudgetExceeded {
                    used,
                    requested,
                    limit: MAX_WORKSPACE_GRAMMAR_CACHE_BYTES,
                });
            };
            if next > MAX_WORKSPACE_GRAMMAR_CACHE_BYTES {
                return Err(GrammarError::WorkspaceBudgetExceeded {
                    used,
                    requested,
                    limit: MAX_WORKSPACE_GRAMMAR_CACHE_BYTES,
                });
            }
            match WORKSPACE_BYTES.compare_exchange_weak(
                used,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.bytes = target;
                    return Ok(());
                }
                Err(actual) => used = actual,
            }
        }
    }
}

impl Drop for BudgetLease {
    /// Returns a grammar's cache charge only after the final engine handle is dropped.
    fn drop(&mut self) {
        WORKSPACE_BYTES.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

/// Small compare-exchange gate shared by all active grammar compilation paths.
#[derive(Debug)]
pub(super) struct CompilationLimiter {
    active: AtomicUsize,
}

impl CompilationLimiter {
    /// Creates an empty limiter for production or deterministic unit fixtures.
    pub(super) const fn new() -> Self {
        Self {
            active: AtomicUsize::new(0),
        }
    }

    /// Claims one of the two active compile slots without waiting on a worker thread.
    fn acquire(&self) -> Result<CompilationPermit<'_>, GrammarError> {
        let mut active = self.active.load(Ordering::Acquire);
        loop {
            if active >= MAX_CONCURRENT_COMPILATIONS {
                return Err(GrammarError::CompilationConcurrencyLimit {
                    active,
                    limit: MAX_CONCURRENT_COMPILATIONS,
                });
            }
            match self.active.compare_exchange_weak(
                active,
                active + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(CompilationPermit { limiter: self }),
                Err(actual) => active = actual,
            }
        }
    }
}

/// RAII token that decrements the active compiler count on every exit path.
pub(super) struct CompilationPermit<'a> {
    limiter: &'a CompilationLimiter,
}

impl CompilationPermit<'_> {
    /// Claims a production compile slot under the workspace-wide concurrency limit.
    pub(super) fn acquire() -> Result<CompilationPermit<'static>, GrammarError> {
        GLOBAL_COMPILATIONS.acquire()
    }
}

impl Drop for CompilationPermit<'_> {
    /// Releases one active compiler slot when compilation succeeds or fails.
    fn drop(&mut self) {
        self.limiter.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::CompilationLimiter;
    use crate::grammars::GrammarError;

    /// Confirms the limiter admits exactly two concurrent compile permits.
    #[test]
    fn compilation_limiter_rejects_a_third_active_candidate() {
        let limiter = CompilationLimiter::new();
        let first = limiter.acquire();
        let second = limiter.acquire();
        assert!(first.is_ok());
        assert!(second.is_ok());
        assert!(matches!(
            limiter.acquire(),
            Err(GrammarError::CompilationConcurrencyLimit {
                active: 2,
                limit: 2
            })
        ));
        drop(first);
        assert!(limiter.acquire().is_ok());
    }
}
