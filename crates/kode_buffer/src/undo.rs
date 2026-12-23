// @author kongweiguang

//! Atomic multi-edit transactions and a coalescing undo/redo tree.

use std::time::{Duration, Instant};

use crate::{BufferError, ByteOffset, DocumentRevision, SelectionSet, TextBuffer};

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
struct HistoryEntry {
    forward: Vec<Edit>,
    inverse: Vec<Edit>,
    before: Option<SelectionSet>,
    after: Option<SelectionSet>,
    committed_at: Instant,
}

/// Undo and redo history with a short coalescing window for sequential typing.
#[derive(Debug)]
pub struct UndoTree {
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    coalescing_window: Duration,
}

impl UndoTree {
    /// Creates an empty history with a 500 millisecond typing coalescing window.
    #[must_use]
    pub fn new() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            coalescing_window: Duration::from_millis(500),
        }
    }

    /// Sets the maximum interval between coalesced typing transactions.
    pub fn set_coalescing_window(&mut self, window: Duration) {
        self.coalescing_window = window;
    }

    /// Applies a transaction and records its inverse for undo.
    pub fn apply(
        &mut self,
        buffer: &mut TextBuffer,
        transaction: EditTransaction,
    ) -> Result<(), BufferError> {
        let inverse = buffer.apply_transaction(&transaction)?;
        let entry = HistoryEntry {
            forward: transaction.edits,
            inverse,
            before: transaction.before,
            after: transaction.after,
            committed_at: Instant::now(),
        };
        self.redo.clear();
        if !self.coalesce(entry.clone()) {
            self.undo.push(entry);
        }
        Ok(())
    }

    /// Applies the newest inverse transaction, if any.
    pub fn undo(&mut self, buffer: &mut TextBuffer) -> Result<bool, BufferError> {
        let Some(entry) = self.undo.last().cloned() else {
            return Ok(false);
        };
        let transaction = EditTransaction::new(
            buffer.revision(),
            entry.inverse.clone(),
            entry.after.clone(),
            entry.before.clone(),
        );
        let inverse = buffer.apply_transaction(&transaction)?;
        let _ = self.undo.pop();
        self.redo.push(HistoryEntry {
            forward: entry.forward,
            inverse,
            before: entry.before,
            after: entry.after,
            committed_at: Instant::now(),
        });
        Ok(true)
    }

    /// Reapplies the newest undone transaction, if any.
    pub fn redo(&mut self, buffer: &mut TextBuffer) -> Result<bool, BufferError> {
        let Some(entry) = self.redo.last().cloned() else {
            return Ok(false);
        };
        let transaction = EditTransaction::new(
            buffer.revision(),
            entry.forward.clone(),
            entry.before.clone(),
            entry.after.clone(),
        );
        let inverse = buffer.apply_transaction(&transaction)?;
        let _ = self.redo.pop();
        self.undo.push(HistoryEntry {
            forward: entry.forward,
            inverse,
            before: entry.before,
            after: entry.after,
            committed_at: Instant::now(),
        });
        Ok(true)
    }

    /// Returns whether no undo operation is available.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }

    fn coalesce(&mut self, mut next: HistoryEntry) -> bool {
        let Some(previous) = self.undo.last_mut() else {
            return false;
        };
        if next.committed_at.duration_since(previous.committed_at) > self.coalescing_window
            || previous.forward.len() != 1
            || next.forward.len() != 1
        {
            return false;
        }
        let old = previous.forward[0].clone();
        let new = next.forward[0].clone();
        if old.start != old.end
            || new.start != new.end
            || old.start.0 + old.replacement.len() as u64 != new.start.0
        {
            return false;
        }
        let mut combined = old.replacement;
        combined.push_str(&new.replacement);
        previous.forward[0] = Edit::new(old.start, old.start, combined.clone());
        previous.inverse[0] = Edit::new(
            old.start,
            ByteOffset(old.start.0 + combined.len() as u64),
            String::new(),
        );
        previous.after = next.after.take();
        previous.committed_at = next.committed_at;
        true
    }
}

impl Default for UndoTree {
    fn default() -> Self {
        Self::new()
    }
}
