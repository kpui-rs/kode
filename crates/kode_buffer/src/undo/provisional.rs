// @author kongweiguang
#![deny(unsafe_code)]

//! Provisional preview transactions, non-coalescing commits, and amend helpers for [`UndoTree`].

use std::time::Instant;

use super::{HistoryEntry, HistoryStep, UndoTree, sync_entry_generation};
use crate::{
    BufferError, EditTransaction, HistoryStateId, LineEnding, SelectionSet, TextBuffer,
};

/// Saved undo/redo boundary captured when entering a live provisional preview (e.g. rename).
#[derive(Clone, Debug)]
pub(super) struct ProvisionalState {
    pub(super) undo_len: usize,
    pub(super) redo: Vec<HistoryEntry>,
    pub(super) coalescing_barrier: bool,
}

impl UndoTree {
    /// Seals the current undo group so the next transaction never coalesces into the top entry.
    ///
    /// Intended for IME composition commits, explicit save boundaries, and multi-cursor commands.
    pub fn seal_group(&mut self) {
        self.coalescing_barrier = true;
    }

    /// Applies and records a transaction as an isolated undo step that neither merges backward
    /// into the previous entry nor allows the following keystroke to merge into it.
    pub fn commit_atomic_non_coalescing(
        &mut self,
        buffer: &mut TextBuffer,
        transaction: EditTransaction,
    ) -> Result<(), BufferError> {
        self.coalescing_barrier = true;
        self.apply(buffer, transaction)?;
        self.coalescing_barrier = true;
        Ok(())
    }

    /// Applies `transaction` and folds it into the top undo entry so one undo reverts both steps.
    ///
    /// Designed for asynchronous follow-ups such as LSP `completionItem/resolve` auto-imports.
    /// Each folded step keeps its own coordinate space so multi-step undo/redo stays exact even
    /// when the follow-up edits an earlier offset (e.g. inserting `use ...;` at line 0).
    /// Falls back to a standalone push when the undo stack is empty, when the top entry belongs
    /// to a pre-provisional boundary, or when folding would cross a pinned savepoint.
    pub fn amend_last_transaction(
        &mut self,
        buffer: &mut TextBuffer,
        transaction: EditTransaction,
    ) -> Result<(), BufferError> {
        let floor = self.provisional.as_ref().map_or(0, |p| p.undo_len);
        let saved_state = buffer.saved_history_state_id();
        let pinned_state = self.pinned_state;
        let can_fold = self.undo.len() > floor
            && self.undo.last().is_some_and(|prev| {
                !is_pinned(prev.after_state, saved_state, pinned_state, buffer)
                    && prev.doc_id == buffer.id()
                    && prev.after_state == buffer.history_state_id()
                    && prev.expected_rev == buffer.revision()
            });
        if !can_fold {
            return self.commit_atomic_non_coalescing(buffer, transaction);
        }
        let Some(previous_after_state) = self.undo.last().map(|p| p.after_state) else {
            return self.commit_atomic_non_coalescing(buffer, transaction);
        };
        if let Some(previous) = self.undo.last_mut()
            && !sync_entry_generation(buffer, previous, previous_after_state)
        {
            return Err(BufferError::StaleHistory);
        }
        let inverse = buffer.apply_transaction(&transaction)?;
        let after_state = buffer.history_state_id();
        let post_saved = buffer.saved_history_state_id();
        if is_pinned(after_state, post_saved, pinned_state, buffer) {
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
                before_state: previous_after_state,
                after_state,
                line_ending: None,
                committed_at: Instant::now(),
            };
            self.undo.push(entry);
        } else if let Some(previous) = self.undo.last_mut() {
            previous.steps.push(HistoryStep {
                forward: transaction.edits,
                inverse,
            });
            previous.after = transaction.after;
            previous.after_state = after_state;
            previous.expected_rev = buffer.revision();
            previous.source_generation = buffer.history_epoch();
            previous.committed_at = Instant::now();
        }
        self.redo.clear();
        self.advance_history(buffer);
        self.coalescing_barrier = true;
        Ok(())
    }

    /// Starts a provisional preview scope (such as live rename preview).
    ///
    /// Transactions applied while active never merge into pre-provisional history and can be
    /// reverted with zero residue by [`Self::rollback_provisional`]. Calling this while already
    /// in a provisional scope is a no-op.
    pub fn begin_provisional(&mut self) {
        if self.provisional.is_some() {
            return;
        }
        self.provisional = Some(ProvisionalState {
            undo_len: self.undo.len(),
            redo: std::mem::take(&mut self.redo),
            coalescing_barrier: self.coalescing_barrier,
        });
        self.coalescing_barrier = true;
    }

    /// Reports whether a provisional preview scope is currently active.
    #[must_use]
    pub const fn in_provisional(&self) -> bool {
        self.provisional.is_some()
    }

    /// Reverts every transaction recorded since [`Self::begin_provisional`] and restores the
    /// prior redo stack and coalescing state with zero residue.
    pub fn rollback_provisional(&mut self, buffer: &mut TextBuffer) -> Result<bool, BufferError> {
        let Some(saved) = self.provisional.take() else {
            return Ok(false);
        };
        let mut rolled_back = false;
        while self.undo.len() > saved.undo_len {
            let Some(mut entry) = self.undo.last().cloned() else {
                break;
            };
            let after_state = entry.after_state;
            if entry.doc_id != buffer.id()
                || buffer.history_state_id() != after_state
                || buffer.revision() != entry.expected_rev
                || !sync_entry_generation(buffer, &mut entry, after_state)
            {
                self.provisional = Some(saved);
                return Err(BufferError::StaleHistory);
            }
            self.revert_entry_steps(&entry, buffer)?;
            let _ = self.undo.pop();
            self.advance_history(buffer);
            rolled_back = true;
        }
        self.redo = saved.redo;
        self.coalescing_barrier = saved.coalescing_barrier;
        Ok(rolled_back)
    }

    /// Finalizes a provisional preview while keeping its edits as ordinary undoable history.
    pub fn commit_provisional(&mut self) {
        if self.provisional.take().is_some() {
            self.redo.clear();
            self.coalescing_barrier = true;
        }
    }

    /// Applies a transaction paired with a metadata `LineEnding` transition so undo/redo
    /// restores both buffer bytes and `metadata.line_ending` atomically.
    pub(crate) fn apply_with_line_ending(
        &mut self,
        buffer: &mut TextBuffer,
        transaction: EditTransaction,
        before_eol: LineEnding,
        after_eol: LineEnding,
    ) -> Result<(), BufferError> {
        self.coalescing_barrier = true;
        self.apply(buffer, transaction)?;
        if let Some(entry) = self.undo.last_mut() {
            entry.line_ending = Some((before_eol, after_eol));
        }
        self.coalescing_barrier = true;
        Ok(())
    }

    /// Applies every step's inverse in reverse order and restores the entry's `before_state`.
    pub(super) fn revert_entry_steps(
        &self,
        entry: &HistoryEntry,
        buffer: &mut TextBuffer,
    ) -> Result<(), BufferError> {
        let last_idx = entry.steps.len().saturating_sub(1);
        for (idx, step) in entry.steps.iter().rev().enumerate() {
            let target_state = if idx == last_idx {
                entry.before_state
            } else {
                buffer.history_state_id()
            };
            let tx = EditTransaction::new(
                buffer.revision(),
                step.inverse.clone(),
                if idx == 0 {
                    entry.after.clone()
                } else {
                    None
                },
                if idx == last_idx {
                    entry.before.clone()
                } else {
                    None
                },
            );
            let _ = buffer.apply_history_transaction(&tx, target_state)?;
        }
        if let Some((before_eol, _)) = entry.line_ending {
            buffer.set_line_ending(before_eol);
        }
        Ok(())
    }

    /// Reapplies every step's forward edits in order and restores the entry's `after_state`.
    pub(super) fn apply_entry_steps(
        &self,
        entry: &HistoryEntry,
        buffer: &mut TextBuffer,
    ) -> Result<(), BufferError> {
        let last_idx = entry.steps.len().saturating_sub(1);
        for (idx, step) in entry.steps.iter().enumerate() {
            let target_state = if idx == last_idx {
                entry.after_state
            } else {
                buffer.history_state_id()
            };
            let tx = EditTransaction::new(
                buffer.revision(),
                step.forward.clone(),
                if idx == 0 {
                    entry.before.clone()
                } else {
                    None
                },
                if idx == last_idx {
                    entry.after.clone()
                } else {
                    None
                },
            );
            let _ = buffer.apply_history_transaction(&tx, target_state)?;
        }
        if let Some((_, after_eol)) = entry.line_ending {
            buffer.set_line_ending(after_eol);
        }
        Ok(())
    }

    /// Exposes the newest entry's post-edit selection snapshot when available.
    #[must_use]
    pub fn last_after_selection(&self) -> Option<&SelectionSet> {
        self.undo.last().and_then(|entry| entry.after.as_ref())
    }
}

/// Returns whether `state` is protected as a savepoint or in-flight save snapshot.
fn is_pinned(
    state: HistoryStateId,
    saved_state: Option<HistoryStateId>,
    pinned_state: Option<HistoryStateId>,
    buffer: &TextBuffer,
) -> bool {
    saved_state == Some(state) || pinned_state == Some(state) || buffer.is_inflight_pinned(state)
}
