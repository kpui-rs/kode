// @author kongweiguang
#![deny(unsafe_code)]

//! Explicit document lifecycle state machine shared by save, close, and external-change flows.
//!
//! The six states are the single vocabulary the workbench uses to reason about whether a document
//! may be closed, overwritten, reloaded, or offered as a conflict. `DocumentState::transition`
//! encodes the one legal transition table so callers cannot invent ad-hoc rules.

use kode_buffer::SavePhase;
use kode_core::services::DocumentId;

use super::super::KodeWorkbench;

/// One observable document state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocumentState {
    /// Buffer equals the saved baseline.
    Clean,
    /// Buffer has unsaved edits.
    Dirty,
    /// A save is in progress (temp write / flush / replace / reconcile).
    Saving,
    /// The last save aborted or requires recovery.
    SaveFailed,
    /// Disk changed while the buffer was dirty; awaiting explicit resolution.
    ExternalModified,
    /// The backing file was deleted or moved on disk.
    ExternalDeleted,
}

/// Events that drive a document-state transition.
#[allow(
    dead_code,
    reason = "Events are constructed by callers and unit tests."
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocumentEvent {
    Edit,
    SaveStarted,
    SaveSucceeded,
    SaveFailed,
    ExternalModified,
    ExternalDeleted,
    Reloaded,
    Reverted,
}

impl DocumentState {
    /// Returns the lawful next state for `event`, or `None` for an illegal transition.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "Transition table is exercised by unit tests and callers."
        )
    )]
    pub(crate) const fn transition(self, event: DocumentEvent) -> Option<Self> {
        use DocumentEvent as E;
        match (self, event) {
            (Self::Clean, E::Edit) => Some(Self::Dirty),
            (Self::Clean, E::SaveStarted) => Some(Self::Saving),
            (Self::Clean, E::SaveSucceeded | E::Reloaded | E::Reverted) => Some(Self::Clean),
            (Self::Clean, E::ExternalModified) => Some(Self::ExternalModified),
            (Self::Clean, E::ExternalDeleted) => Some(Self::ExternalDeleted),

            (Self::Dirty, E::Edit) => Some(Self::Dirty),
            (Self::Dirty, E::SaveStarted) => Some(Self::Saving),
            (Self::Dirty, E::SaveSucceeded | E::Reloaded | E::Reverted) => Some(Self::Clean),
            (Self::Dirty, E::SaveFailed) => Some(Self::SaveFailed),
            (Self::Dirty, E::ExternalModified) => Some(Self::ExternalModified),
            (Self::Dirty, E::ExternalDeleted) => Some(Self::ExternalDeleted),

            (Self::Saving, E::SaveSucceeded) => Some(Self::Clean),
            (Self::Saving, E::SaveFailed) => Some(Self::SaveFailed),
            (Self::Saving, E::Edit) => Some(Self::Dirty),
            (Self::Saving, E::ExternalModified) => Some(Self::ExternalModified),
            (Self::Saving, E::ExternalDeleted) => Some(Self::ExternalDeleted),

            (Self::SaveFailed, E::SaveStarted) => Some(Self::Saving),
            (Self::SaveFailed, E::Edit | E::Reverted | E::Reloaded) => Some(Self::Dirty),
            (Self::SaveFailed, E::ExternalModified) => Some(Self::ExternalModified),
            (Self::SaveFailed, E::ExternalDeleted) => Some(Self::ExternalDeleted),

            (Self::ExternalModified, E::Edit | E::Reverted) => Some(Self::Dirty),
            (Self::ExternalModified, E::Reloaded) => Some(Self::Clean),
            (Self::ExternalModified, E::SaveStarted) => Some(Self::Saving),
            (Self::ExternalModified, E::ExternalDeleted) => Some(Self::ExternalDeleted),

            (Self::ExternalDeleted, E::Edit) => Some(Self::Dirty),
            (Self::ExternalDeleted, E::SaveStarted) => Some(Self::Saving),
            (Self::ExternalDeleted, E::Reloaded | E::Reverted) => Some(Self::Clean),
            (Self::ExternalDeleted, E::ExternalModified) => Some(Self::ExternalModified),

            (Self::ExternalDeleted, E::SaveSucceeded | E::SaveFailed)
            | (Self::ExternalModified, E::SaveSucceeded | E::SaveFailed) => None,
            (Self::Clean, E::SaveFailed) => None,
            _ => None,
        }
    }

    /// Returns whether the state represents unsaved user work that must block a silent close.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Queried by close negotiation and unit tests.")
    )]
    pub(crate) const fn holds_unsaved_work(self) -> bool {
        matches!(self, Self::Dirty | Self::Saving | Self::SaveFailed)
    }
}

impl KodeWorkbench {
    /// Resolves the authoritative lifecycle state for `document_id`.
    #[allow(
        dead_code,
        reason = "Lifecycle state is consumed by close/external tests and future UI badges."
    )]
    pub(crate) fn document_state(&self, document_id: DocumentId) -> Option<DocumentState> {
        if self.w8.external_conflicts.contains_key(&document_id) {
            return Some(DocumentState::ExternalModified);
        }
        let buffer = self.registry.document(document_id)?.buffer();
        if matches!(
            buffer.save_phase(),
            SavePhase::Aborted | SavePhase::RecoveryRequired | SavePhase::Conflict
        ) {
            return Some(DocumentState::SaveFailed);
        }
        if matches!(
            buffer.save_phase(),
            SavePhase::Preparing
                | SavePhase::Writing
                | SavePhase::Validating
                | SavePhase::Publishing
                | SavePhase::Reconciling
                | SavePhase::Adopting
                | SavePhase::RemapPending
        ) {
            return Some(DocumentState::Saving);
        }
        Some(if buffer.is_dirty() {
            DocumentState::Dirty
        } else {
            DocumentState::Clean
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{DocumentEvent as E, DocumentState as S};

    #[test]
    fn legal_transitions_form_one_consistent_table() {
        // Editing a clean document becomes dirty and a save cycle returns it to clean.
        assert_eq!(S::Clean.transition(E::Edit), Some(S::Dirty));
        assert_eq!(S::Dirty.transition(E::SaveStarted), Some(S::Saving));
        assert_eq!(S::Saving.transition(E::SaveSucceeded), Some(S::Clean));
        // A failed save is recoverable through another save or an edit.
        assert_eq!(S::Saving.transition(E::SaveFailed), Some(S::SaveFailed));
        assert_eq!(S::SaveFailed.transition(E::SaveStarted), Some(S::Saving));
        // External modification never silently discards local edits.
        assert_eq!(
            S::Dirty.transition(E::ExternalModified),
            Some(S::ExternalModified)
        );
        assert_eq!(S::ExternalModified.transition(E::Reloaded), Some(S::Clean));
        // Illegal combinations stay illegal.
        assert_eq!(S::Clean.transition(E::SaveFailed), None);
        assert_eq!(S::Saving.transition(E::SaveSucceeded), Some(S::Clean));
        assert!(S::Dirty.holds_unsaved_work());
        assert!(!S::Clean.holds_unsaved_work());
    }
}
