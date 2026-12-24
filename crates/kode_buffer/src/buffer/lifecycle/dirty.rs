// @author kongweiguang
#![deny(unsafe_code)]

//! Savepoint queries and dirty-state recomputation for the document lifecycle.
//! Keeping these helpers together ensures every transition uses the same pinned snapshots.

use super::super::{HistoryStateId, TextBuffer};

impl TextBuffer {
    /// Returns whether persistent metadata changed since the savepoint.
    #[must_use]
    pub fn is_metadata_dirty(&self) -> bool {
        self.effective_meta_dirty()
    }

    /// Returns the effective savepoint after observing any completed file save.
    pub(crate) fn effective_saved_state(&self) -> Option<HistoryStateId> {
        if self.saved_state.is_none() && !self.dirty && self.saved_revision == self.revision {
            // A newly created file can be saved before its first edit, leaving revision unchanged.
            return Some(self.current_state);
        }
        self.saved_state
    }

    /// Returns effective metadata dirt after observing any completed file save.
    pub(crate) fn effective_meta_dirty(&self) -> bool {
        self.metadata.persistent_snapshot() != self.saved_metadata
    }

    /// Recomputes dirty state from the pinned content and metadata snapshots.
    pub(crate) fn refresh_dirty(&mut self) {
        self.dirty = self.effective_meta_dirty()
            || self.orphaned_deleted
            || self.saved_state != Some(self.current_state);
    }
}
