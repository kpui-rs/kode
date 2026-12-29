// @author kongweiguang
#![deny(unsafe_code)]

//! Atomic multi-edit transactions and a coalescing undo/redo tree.

mod provisional;

use std::time::{Duration, Instant};

use provisional::ProvisionalState;

use crate::{
    BufferError, ByteOffset, DocumentId, DocumentRevision, HistoryStateId, LineEnding,
    SelectionSet, SourceGeneration, TextBuffer,
};

/// One replacement in a transaction's original document coordinate space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    start: ByteOffset,
    end: ByteOffset,
    replacement: String,
}

impl Edit {
    /// Creates a replacement of the half-open byte range `start..end`.
    #[must_use]
    pub fn new(start: ByteOffset, end: ByteOffset, replacement: impl Into<String>) -> Self {
        Self {
            start,
            end,
            replacement: replacement.into(),
        }
    }
    /// Returns the inclusive start boundary of the replaced range.
    #[must_use]
    pub const fn start(&self) -> ByteOffset {
        self.start
    }
    /// Returns the exclusive end boundary of the replaced range.
    #[must_use]
    pub const fn end(&self) -> ByteOffset {
        self.end
    }
    /// Returns inserted UTF-8 text.
    #[must_use]
    pub fn replacement(&self) -> &str {
        &self.replacement
    }
}

/// A batch of non-overlapping edits and its optional cursor snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditTransaction {
    base_revision: DocumentRevision,
    edits: Vec<Edit>,
    before: Option<SelectionSet>,
    after: Option<SelectionSet>,
}

impl EditTransaction {
    /// Creates a transaction; edits are validated and applied in descending byte order by the buffer.
    #[must_use]
    pub fn new(
        base_revision: DocumentRevision,
        edits: Vec<Edit>,
        before: Option<SelectionSet>,
        after: Option<SelectionSet>,
    ) -> Self {
        Self {
            base_revision,
            edits,
            before,
            after,
        }
    }
    /// Creates a single-range transaction.
    #[must_use]
    pub fn single(
        base_revision: DocumentRevision,
        start: ByteOffset,
        end: ByteOffset,
        replacement: impl Into<String>,
    ) -> Self {
        Self::new(
            base_revision,
            vec![Edit::new(start, end, replacement)],
            None,
            None,
        )
    }
    /// Returns the base revision required for application.
    #[must_use]
    pub const fn base_revision(&self) -> DocumentRevision {
        self.base_revision
    }
    /// Returns the edits in caller coordinate order.
    #[must_use]
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }
    /// Returns the pre-edit selection snapshot when supplied.
    #[must_use]
    pub const fn before_selection(&self) -> Option<&SelectionSet> {
        self.before.as_ref()
    }
    /// Returns the post-edit selection snapshot when supplied.
    #[must_use]
    pub const fn after_selection(&self) -> Option<&SelectionSet> {
        self.after.as_ref()
    }
}

#[derive(Clone, Debug)]
struct HistoryStep {
    forward: Vec<Edit>,
    inverse: Vec<Edit>,
}

#[derive(Clone, Debug)]
struct HistoryEntry {
    doc_id: DocumentId,
    source_generation: SourceGeneration,
    expected_rev: DocumentRevision,
    steps: Vec<HistoryStep>,
    before: Option<SelectionSet>,
    after: Option<SelectionSet>,
    before_state: HistoryStateId,
    after_state: HistoryStateId,
    line_ending: Option<(LineEnding, LineEnding)>,
    committed_at: Instant,
}

/// Undo and redo history with a short coalescing window for sequential typing.
#[derive(Debug)]
pub struct UndoTree {
    doc_id: Option<DocumentId>,
    source_generation: Option<SourceGeneration>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    coalescing_window: Duration,
    coalescing_barrier: bool,
    pinned_state: Option<HistoryStateId>,
    provisional: Option<ProvisionalState>,
}

impl UndoTree {
    /// Creates an empty history with a 500 millisecond typing coalescing window.
    #[must_use]
    pub fn new() -> Self {
        Self {
            doc_id: None,
            source_generation: None,
            undo: Vec::new(),
            redo: Vec::new(),
            coalescing_window: Duration::from_millis(500),
            coalescing_barrier: false,
            pinned_state: None,
            provisional: None,
        }
    }

    /// Sets the maximum interval between coalesced typing transactions.
    pub fn set_coalescing_window(&mut self, window: Duration) {
        self.coalescing_window = window;
    }

    /// Prevents the next successful transaction from coalescing into the previous entry.
    pub fn break_coalescing(&mut self) {
        self.coalescing_barrier = true;
    }

    /// Pins a tree-local state against coalescing without changing buffer dirty tracking.
    pub fn mark_saved(&mut self, state: HistoryStateId) {
        self.pinned_state = Some(state);
        self.coalescing_barrier = true;
    }

    /// Returns the tree-local state pinned by `mark_saved`.
    #[must_use]
    pub const fn saved_state(&self) -> Option<HistoryStateId> {
        self.pinned_state
    }

    /// Returns the number of entries available for undo.
    #[must_use]
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Returns the number of entries available for redo.
    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// Applies a transaction and records its normalized inverse for undo.
    pub fn apply(
        &mut self,
        buffer: &mut TextBuffer,
        transaction: EditTransaction,
    ) -> Result<(), BufferError> {
        if self.doc_id.is_some_and(|id| id != buffer.id()) {
            return Err(BufferError::StaleHistory);
        }
        let before_state = buffer.history_state_id();
        let before_rev = buffer.revision();
        if let Some(previous) = self.undo.last_mut() {
            if previous.after_state != before_state
                || previous.expected_rev != before_rev
                || !sync_entry_generation(buffer, previous, previous.after_state)
            {
                return Err(BufferError::StaleHistory);
            }
            self.source_generation = Some(buffer.history_epoch());
        } else if self
            .source_generation
            .is_some_and(|generation| generation != buffer.history_epoch())
        {
            if !self.redo.is_empty() || buffer.saved_history_state_id() != Some(before_state) {
                return Err(BufferError::StaleHistory);
            }
            self.source_generation = Some(buffer.history_epoch());
        }
        let inverse = buffer.apply_transaction(&transaction)?;
        let after_state = buffer.history_state_id();
        let entry = HistoryEntry {
            doc_id: buffer.id(),
            source_generation: buffer.history_epoch(),
            expected_rev: buffer.revision(),
            steps: vec![HistoryStep {
                forward: transaction.edits,
                inverse,
            }],
            before: transaction.before,
            after: transaction.after,
            before_state,
            after_state,
            line_ending: None,
            committed_at: Instant::now(),
        };
        self.doc_id = Some(buffer.id());
        self.source_generation = Some(buffer.history_epoch());
        self.redo.clear();
        let saved_state = buffer.saved_history_state_id();
        let pinned_state = self.pinned_state;
        if !self.coalesce(entry.clone(), saved_state, pinned_state, buffer) {
            self.undo.push(entry);
        }
        self.advance_history(buffer);
        self.coalescing_barrier = false;
        Ok(())
    }

    /// Applies the newest inverse transaction, if any, without side effects on failure.
    pub fn undo(&mut self, buffer: &mut TextBuffer) -> Result<bool, BufferError> {
        let floor = self.provisional.as_ref().map_or(0, |p| p.undo_len);
        if self.undo.len() <= floor {
            return Ok(false);
        }
        let Some(mut entry) = self.undo.last().cloned() else {
            return Ok(false);
        };
        let saved_state = entry.after_state;
        if entry.doc_id != buffer.id()
            || buffer.history_state_id() != saved_state
            || buffer.revision() != entry.expected_rev
            || !sync_entry_generation(buffer, &mut entry, saved_state)
        {
            return Err(BufferError::StaleHistory);
        }
        self.revert_entry_steps(&entry, buffer)?;
        let _ = self.undo.pop();
        self.redo.push(entry);
        self.advance_history(buffer);
        self.coalescing_barrier = true;
        Ok(true)
    }

    /// Reapplies the newest undone transaction, if any, without side effects on failure.
    pub fn redo(&mut self, buffer: &mut TextBuffer) -> Result<bool, BufferError> {
        let Some(mut entry) = self.redo.last().cloned() else {
            return Ok(false);
        };
        let saved_state = entry.before_state;
        if entry.doc_id != buffer.id()
            || buffer.history_state_id() != saved_state
            || buffer.revision() != entry.expected_rev
            || !sync_entry_generation(buffer, &mut entry, saved_state)
        {
            return Err(BufferError::StaleHistory);
        }
        self.apply_entry_steps(&entry, buffer)?;
        let _ = self.redo.pop();
        self.undo.push(entry);
        self.advance_history(buffer);
        self.coalescing_barrier = true;
        Ok(true)
    }

    /// Seeds the original recovered entry and undoes it through the normal history path.
    pub fn undo_recovered(&mut self, buffer: &mut TextBuffer) -> Result<bool, BufferError> {
        if buffer.recovered_undo_unavailable_reason().is_some() {
            return Ok(false);
        }
        let forward = buffer.recovered_forward_edits().to_vec();
        let inverse = buffer.recovered_inverse_edits().to_vec();
        if forward.is_empty() || inverse.is_empty() {
            return Ok(false);
        }
        if self.doc_id.is_some_and(|id| id != buffer.id()) {
            return Err(BufferError::StaleHistory);
        }
        let before_state = buffer
            .recovered_undo_state
            .ok_or(BufferError::StaleHistory)?;
        let disk_savepoint = buffer.saved_history_state_id().unwrap_or(before_state);
        let after_state = buffer.history_state_id();
        let expected_rev = buffer.revision();
        if let Some(previous) = self.undo.last() {
            if previous.after_state != after_state
                || previous.expected_rev != expected_rev
                || previous.source_generation != buffer.history_epoch()
            {
                return Err(BufferError::StaleHistory);
            }
        } else if !self.redo.is_empty() {
            return Err(BufferError::StaleHistory);
        }
        let entry = HistoryEntry {
            doc_id: buffer.id(),
            source_generation: buffer.history_epoch(),
            expected_rev,
            steps: vec![HistoryStep { forward, inverse }],
            before: None,
            after: None,
            before_state,
            after_state,
            line_ending: None,
            committed_at: Instant::now(),
        };
        let old_doc = self.doc_id;
        let old_generation = self.source_generation;
        let old_pin = self.pinned_state;
        self.undo.push(entry);
        self.doc_id = Some(buffer.id());
        self.source_generation = Some(buffer.history_epoch());
        self.pinned_state = Some(disk_savepoint);
        let result = self.undo(buffer);
        if result.is_err() {
            self.undo.pop();
            self.doc_id = old_doc;
            self.source_generation = old_generation;
            self.pinned_state = old_pin;
        }
        result
    }

    /// Returns whether no undo operation is available.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }

    fn coalesce(
        &mut self,
        mut next: HistoryEntry,
        saved_state: Option<HistoryStateId>,
        pinned_state: Option<HistoryStateId>,
        buffer: &TextBuffer,
    ) -> bool {
        let floor = self.provisional.as_ref().map_or(0, |p| p.undo_len);
        if self.coalescing_barrier || self.undo.len() <= floor {
            return false;
        }
        let Some(previous) = self.undo.last_mut() else {
            return false;
        };
        if previous.steps.len() != 1 || next.steps.len() != 1 || previous.line_ending.is_some() {
            return false;
        }
        let is_pinned = |state| {
            saved_state == Some(state)
                || pinned_state == Some(state)
                || buffer.is_inflight_pinned(state)
        };
        if is_pinned(previous.after_state)
            || is_pinned(next.before_state)
            || is_pinned(next.after_state)
        {
            return false;
        }
        if next.committed_at.duration_since(previous.committed_at) > self.coalescing_window
            || previous.steps[0].forward.len() != 1
            || next.steps[0].forward.len() != 1
        {
            return false;
        }
        let old = previous.steps[0].forward[0].clone();
        let new = next.steps[0].forward[0].clone();
        if old.start != old.end
            || new.start != new.end
            || old.start.0 + old.replacement.len() as u64 != new.start.0
        {
            return false;
        }
        let mut combined = old.replacement;
        combined.push_str(&new.replacement);
        previous.steps[0].forward[0] = Edit::new(old.start, old.start, combined.clone());
        previous.steps[0].inverse[0] = Edit::new(
            old.start,
            ByteOffset(old.start.0 + combined.len() as u64),
            String::new(),
        );
        previous.after_state = next.after_state;
        previous.expected_rev = next.expected_rev;
        previous.source_generation = next.source_generation;
        previous.after = next.after.take();
        previous.committed_at = next.committed_at;
        true
    }

    /// Advances every entry after a successful operation to preserve strict continuity.
    fn advance_history(&mut self, buffer: &TextBuffer) {
        for entry in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            entry.expected_rev = buffer.revision();
            entry.source_generation = buffer.history_epoch();
        }
        self.source_generation = Some(buffer.history_epoch());
    }
}

/// Accepts a generation change only for a revision- and savepoint-identical transition.
fn sync_entry_generation(
    buffer: &TextBuffer,
    entry: &mut HistoryEntry,
    saved_state: HistoryStateId,
) -> bool {
    if entry.source_generation == buffer.history_epoch() {
        return true;
    }
    if buffer.revision() == entry.expected_rev
        && buffer.saved_history_state_id() == Some(saved_state)
    {
        entry.source_generation = buffer.history_epoch();
        return true;
    }
    false
}

impl Default for UndoTree {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod rework_tests;
#[cfg(test)]
mod tests;
