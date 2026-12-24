// @author kongweiguang
#![deny(unsafe_code)]

//! One-pass close blockers spanning documents, publications, terminals, and WAL writes.

use crate::services::identity::DocumentId;

use super::registry::ResourceId;

/// The four independent categories that can veto destructive close.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CloseBlockerCategory {
    /// A dirty buffer would lose its last owning view.
    DirtyDocument,
    /// A save or publication has not reached a settled outcome.
    PendingPublication,
    /// A terminal is active or its lifecycle state is uncertain.
    ActiveTerminal,
    /// Accepted recovery work has not been confirmed durable.
    PendingWalWrite,
}

/// One typed reason that destructive close requires approval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseBlocker {
    category: CloseBlockerCategory,
    document_id: Option<DocumentId>,
    resource_id: Option<ResourceId>,
    detail: String,
}

impl CloseBlocker {
    /// Creates a blocker while keeping optional document identities explicit.
    #[must_use]
    pub fn new(
        category: CloseBlockerCategory,
        document_id: Option<DocumentId>,
        resource_id: Option<ResourceId>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            category,
            document_id,
            resource_id,
            detail: detail.into(),
        }
    }

    /// Returns the blocker category.
    #[must_use]
    pub const fn category(&self) -> CloseBlockerCategory {
        self.category
    }

    /// Returns the affected document when the blocker is document-scoped.
    #[must_use]
    pub const fn document_id(&self) -> Option<DocumentId> {
        self.document_id
    }

    /// Returns the affected resource when one is registered.
    #[must_use]
    pub const fn resource_id(&self) -> Option<ResourceId> {
        self.resource_id
    }

    /// Returns the user-visible explanation.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

/// A complete immutable close-negotiation snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloseNegotiationReport {
    dirty_documents: Vec<CloseBlocker>,
    pending_publications: Vec<CloseBlocker>,
    active_terminals: Vec<CloseBlocker>,
    pending_wal_writes: Vec<CloseBlocker>,
}

impl CloseNegotiationReport {
    /// Builds a report from all four categories collected in one pass.
    #[must_use]
    pub fn new(
        dirty_documents: Vec<CloseBlocker>,
        pending_publications: Vec<CloseBlocker>,
        active_terminals: Vec<CloseBlocker>,
        pending_wal_writes: Vec<CloseBlocker>,
    ) -> Self {
        Self {
            dirty_documents,
            pending_publications,
            active_terminals,
            pending_wal_writes,
        }
    }

    /// Returns dirty documents that would lose their final view.
    #[must_use]
    pub fn dirty_documents(&self) -> &[CloseBlocker] {
        &self.dirty_documents
    }

    /// Returns in-flight saves and unresolved publication outcomes.
    #[must_use]
    pub fn pending_publications(&self) -> &[CloseBlocker] {
        &self.pending_publications
    }

    /// Returns active or uncertain terminal sessions.
    #[must_use]
    pub fn active_terminals(&self) -> &[CloseBlocker] {
        &self.active_terminals
    }

    /// Returns accepted WAL work that is not confirmed durable.
    #[must_use]
    pub fn pending_wal_writes(&self) -> &[CloseBlocker] {
        &self.pending_wal_writes
    }

    /// Returns whether no category contains a blocker.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.dirty_documents.is_empty()
            && self.pending_publications.is_empty()
            && self.active_terminals.is_empty()
            && self.pending_wal_writes.is_empty()
    }

    /// Returns the total number of independent blockers.
    #[must_use]
    pub fn blocker_count(&self) -> usize {
        self.dirty_documents
            .len()
            .saturating_add(self.pending_publications.len())
            .saturating_add(self.active_terminals.len())
            .saturating_add(self.pending_wal_writes.len())
    }
}
