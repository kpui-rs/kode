// @author kongweiguang
#![deny(unsafe_code)]

//! Savepoint queries and dirty-state recomputation for the document lifecycle.
//! Keeping these helpers together ensures every transition uses the same pinned snapshots.

use super::super::piece_table::PieceTable;
use super::super::{HistoryStateId, MetadataSnapshot, TextBuffer};

/// Maximum document byte size hashed live on edits to detect byte-identical revert to disk.
/// Larger documents fall back strictly to `HistoryStateId` equality so keystrokes stay O(1).
pub(crate) const MAX_LIVE_CONTENT_DIGEST_BYTES: u64 = 4 * 1024 * 1024;

impl TextBuffer {
    /// Pins `state` and the current persistent metadata as the clean savepoint.
    pub fn mark_saved(&mut self, state: HistoryStateId) {
        let metadata = self.metadata.persistent_snapshot();
        self.mark_saved_with_metadata(state, metadata);
    }

    /// Pins the exact content and metadata snapshots produced by one save.
    pub(crate) fn mark_saved_with_metadata(
        &mut self,
        state: HistoryStateId,
        metadata: MetadataSnapshot,
    ) {
        self.saved_state = Some(state);
        self.saved_state_revision = self.saved_revision;
        self.saved_metadata = metadata;
        self.saved_content_digest = if state == self.current_state {
            Self::bounded_content_digest(&self.table)
        } else {
            None
        };
        self.orphaned_deleted = false;
        self.refresh_dirty();
    }

    /// Pins the current content state as the clean savepoint and returns its identity.
    #[must_use]
    pub fn mark_saved_current(&mut self) -> HistoryStateId {
        let state = self.current_state;
        self.mark_saved(state);
        state
    }

    /// Captures a bounded `(fnv1a_64, byte_len)` content digest for clean-revert detection.
    pub(crate) fn bounded_content_digest(table: &PieceTable) -> Option<(u64, u64)> {
        if table.len() > MAX_LIVE_CONTENT_DIGEST_BYTES {
            return None;
        }
        table.content_digest().ok()
    }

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

    /// Recomputes dirty state from the pinned history state, content digest, and metadata.
    pub(crate) fn refresh_dirty(&mut self) {
        if self.saved_state == Some(self.current_state) {
            self.content_matches_saved = true;
        } else if let Some((saved_hash, saved_len)) = self.saved_content_digest {
            // Fast-path length mismatch avoids scanning document bytes on normal typing.
            self.content_matches_saved = self.table.len() == saved_len
                && saved_len <= MAX_LIVE_CONTENT_DIGEST_BYTES
                && self.table.content_digest().ok() == Some((saved_hash, saved_len));
        } else {
            self.content_matches_saved = false;
        }
        self.dirty = self.effective_meta_dirty()
            || self.orphaned_deleted
            || !self.content_matches_saved;
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::TextBuffer;
    use crate::{ByteOffset, Edit, EditTransaction, TextEncoding};

    fn replace(buffer: &mut TextBuffer, start: u64, end: u64, text: &str) {
        let tx = EditTransaction::new(
            buffer.revision(),
            vec![Edit::new(ByteOffset(start), ByteOffset(end), text)],
            None,
            None,
        );
        let applied = buffer.apply_transaction(&tx);
        assert!(applied.is_ok(), "transaction failed: {applied:?}");
    }

    #[test]
    fn typing_then_deleting_back_to_saved_bytes_clears_dirty_flag() {
        let mut buf = TextBuffer::new("hello\n").unwrap_or_else(|e| panic!("{e}"));
        assert!(!buf.is_dirty());
        let saved_state = buf.history_state_id();

        replace(&mut buf, 5, 5, "a");
        assert!(buf.is_dirty());

        // Forward edit advances HistoryStateId past saved_state, yet bytes match disk again.
        replace(&mut buf, 5, 6, "");
        assert_ne!(buf.history_state_id(), saved_state);
        assert!(!buf.is_dirty());

        // Multiple forward edits reverting to identical bytes also clear dirty.
        replace(&mut buf, 0, 1, "H");
        assert!(buf.is_dirty());
        replace(&mut buf, 0, 1, "h");
        assert!(!buf.is_dirty());
    }

    #[test]
    fn unsaved_create_metadata_change_and_stale_mark_saved_stay_dirty() {
        let created = TextBuffer::create("untitled.txt", "").unwrap_or_else(|e| panic!("{e}"));
        assert!(created.is_dirty());

        let mut buf = TextBuffer::new("abc").unwrap_or_else(|e| panic!("{e}"));
        buf.set_encoding(TextEncoding::Utf16Le);
        assert!(buf.is_dirty(), "metadata change must keep buffer dirty");

        let mut stale = TextBuffer::new("abc").unwrap_or_else(|e| panic!("{e}"));
        let old_state = stale.history_state_id();
        replace(&mut stale, 3, 3, "!");
        assert!(stale.is_dirty());
        stale.mark_saved(old_state);
        assert!(
            stale.is_dirty(),
            "saving an older state must not adopt newer bytes as clean digest"
        );
    }
}
