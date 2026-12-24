// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit reconciliation data emitted when workspace trust is revoked.

/// Describes work cancelled before publication separately from work already published.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TrustRevocationReport {
    cancelled_queued_tasks: Vec<String>,
    published_actions: Vec<String>,
}

impl TrustRevocationReport {
    /// Creates a report from stable host operation identifiers.
    #[must_use]
    pub fn new(cancelled_queued_tasks: Vec<String>, published_actions: Vec<String>) -> Self {
        Self {
            cancelled_queued_tasks,
            published_actions,
        }
    }

    /// Returns queued operations that must be cancelled and must not be published.
    #[must_use]
    pub fn cancelled_queued_tasks(&self) -> &[String] {
        &self.cancelled_queued_tasks
    }

    /// Alias for consumers that name the report section after the cancellation event.
    #[must_use]
    pub fn queued_cancellations(&self) -> &[String] {
        self.cancelled_queued_tasks()
    }

    /// Returns already-published external actions requiring explicit reconciliation.
    ///
    /// These identifiers are deliberately not described as rolled back: the external effect
    /// may already be visible and needs a host-driven compensation or verification decision.
    #[must_use]
    pub fn published_actions(&self) -> &[String] {
        &self.published_actions
    }

    /// Alias for the reconciliation queue.
    #[must_use]
    pub fn reconciliation_actions(&self) -> &[String] {
        self.published_actions()
    }

    /// Returns whether any queued operation was cancelled.
    #[must_use]
    pub fn has_queued_cancellations(&self) -> bool {
        !self.cancelled_queued_tasks.is_empty()
    }

    /// Returns whether any published operation needs reconciliation.
    #[must_use]
    pub fn needs_reconciliation(&self) -> bool {
        !self.published_actions.is_empty()
    }

    /// Returns whether neither work category is present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cancelled_queued_tasks.is_empty() && self.published_actions.is_empty()
    }
}
