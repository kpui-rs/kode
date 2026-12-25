// @author kongweiguang
#![deny(unsafe_code)]

//! Lockstep undo/redo cursor and sibling-view selection snapshot helpers.

use std::collections::BTreeSet;

use kode_buffer::UndoTree;
use kode_core::services::{DocumentId, ViewId};

use super::super::KodeWorkbench;
use super::super::cursor::ViewCursorState;

/// One lockstep undo/redo snapshot covering the active caret, edit delta, and all sibling views.
#[derive(Clone, Debug)]
pub(super) struct CursorHistoryEntry {
    pub(super) before_cursor: u64,
    pub(super) after_cursor: u64,
    pub(super) edit_start: u64,
    pub(super) edit_old_end: u64,
    pub(super) edit_new_end: u64,
    pub(super) before_views: Vec<(ViewId, ViewCursorState)>,
    pub(super) after_views: Vec<(ViewId, ViewCursorState)>,
}

/// Returned history step payload used to restore/transform all owning views on undo or redo.
pub(super) struct HistoryStepRestore {
    pub(super) cursor: u64,
    pub(super) edit_start: u64,
    pub(super) edit_from_end: u64,
    pub(super) edit_to_end: u64,
    pub(super) views: Vec<(ViewId, ViewCursorState)>,
}

/// Per-document undo tree paired with lockstep before/after cursor and sibling-view snapshots.
#[derive(Debug, Default)]
pub(crate) struct DocumentUndoState {
    pub(super) tree: UndoTree,
    undo_cursors: Vec<CursorHistoryEntry>,
    redo_cursors: Vec<CursorHistoryEntry>,
}

impl DocumentUndoState {
    /// Applies one non-coalescing transaction and clears stale cursor snapshots.
    pub(crate) fn apply_external_transaction(
        &mut self,
        buffer: &mut kode_buffer::TextBuffer,
        tx: kode_buffer::EditTransaction,
    ) -> Result<(), String> {
        self.tree.break_coalescing();
        let reset_history = match self.tree.apply(buffer, tx.clone()) {
            Ok(()) => false,
            Err(kode_buffer::BufferError::StaleHistory) => {
                let mut fresh = UndoTree::new();
                fresh
                    .apply(buffer, tx)
                    .map_err(|e| format!("dirty replace rejected: {e}"))?;
                self.tree = fresh;
                true
            }
            Err(error) => return Err(format!("dirty replace rejected: {error}")),
        };
        if reset_history {
            self.undo_cursors.clear();
        }
        self.redo_cursors.clear();
        Ok(())
    }

    /// Records one transition aligned with `UndoTree` push, coalesce, and reset behavior.
    pub(super) fn record_transition(
        &mut self,
        prev_depth: usize,
        reset_history: bool,
        step: CursorHistoryEntry,
    ) {
        if reset_history {
            self.undo_cursors.clear();
            self.redo_cursors.clear();
            self.undo_cursors.push(step);
            return;
        }
        self.redo_cursors.clear();
        if self.tree.undo_depth() > prev_depth {
            self.undo_cursors.push(step);
        } else if let Some(last) = self.undo_cursors.last_mut() {
            last.after_cursor = step.after_cursor;
            last.after_views = step.after_views;
            last.edit_new_end = step.edit_new_end;
        }
    }

    /// Transfers one snapshot pair between undo and redo stacks on history traversal.
    pub(super) fn pop_transition(&mut self, is_undo: bool) -> Option<HistoryStepRestore> {
        if is_undo {
            let pair = self.undo_cursors.pop()?;
            let result = HistoryStepRestore {
                cursor: pair.before_cursor,
                edit_start: pair.edit_start,
                edit_from_end: pair.edit_new_end,
                edit_to_end: pair.edit_old_end,
                views: pair.before_views.clone(),
            };
            self.redo_cursors.push(pair);
            Some(result)
        } else {
            let pair = self.redo_cursors.pop()?;
            let result = HistoryStepRestore {
                cursor: pair.after_cursor,
                edit_start: pair.edit_start,
                edit_from_end: pair.edit_old_end,
                edit_to_end: pair.edit_new_end,
                views: pair.after_views.clone(),
            };
            self.undo_cursors.push(pair);
            Some(result)
        }
    }
}

impl KodeWorkbench {
    /// Captures all cursor/selection states for views backed by `document_id`.
    pub(super) fn capture_views_for_document(
        &self,
        document_id: DocumentId,
    ) -> Vec<(ViewId, ViewCursorState)> {
        self.registry
            .views_for_document(document_id)
            .into_iter()
            .map(|view_id| {
                (
                    view_id,
                    self.view_states.get(&view_id).copied().unwrap_or_default(),
                )
            })
            .collect()
    }

    /// Restores captured view snapshots and transforms surviving views created after the edit.
    pub(super) fn restore_views_for_document(
        &mut self,
        document_id: DocumentId,
        restore: &HistoryStepRestore,
    ) {
        let valid_views: BTreeSet<_> = self
            .registry
            .views_for_document(document_id)
            .into_iter()
            .collect();
        let mut restored_ids = BTreeSet::new();
        for &(view_id, state) in &restore.views {
            if valid_views.contains(&view_id) {
                self.view_states.insert(view_id, state);
                restored_ids.insert(view_id);
            }
        }
        // Surviving split views opened after the edit are absent from the snapshot: transform them.
        for view_id in valid_views {
            if restored_ids.contains(&view_id) {
                continue;
            }
            if let Some(state) = self.view_states.get_mut(&view_id) {
                state.offset = map_offset(
                    state.offset,
                    restore.edit_start,
                    restore.edit_from_end,
                    restore.edit_to_end,
                );
                state.selection_anchor = state.selection_anchor.map(|anchor| {
                    map_offset(
                        anchor,
                        restore.edit_start,
                        restore.edit_from_end,
                        restore.edit_to_end,
                    )
                });
            }
        }
    }
}

/// Computes the narrowest UTF-8-aligned byte replacement converting `old` into `new`.
pub(super) fn minimal_byte_diff<'a>(old: &str, new: &'a str) -> (u64, u64, &'a str) {
    let old_b = old.as_bytes();
    let new_b = new.as_bytes();
    let mut prefix = 0_usize;
    let max_prefix = old_b.len().min(new_b.len());
    while prefix < max_prefix && old_b[prefix] == new_b[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut suffix = 0_usize;
    let max_suffix = (old_b.len() - prefix).min(new_b.len() - prefix);
    while suffix < max_suffix && old_b[old_b.len() - 1 - suffix] == new_b[new_b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old.is_char_boundary(old_b.len() - suffix)
            || !new.is_char_boundary(new_b.len() - suffix))
    {
        suffix -= 1;
    }
    let old_end = old_b.len() - suffix;
    let new_end = new_b.len() - suffix;
    (prefix as u64, old_end as u64, &new[prefix..new_end])
}

/// Maps one byte offset across a replacement `[start, from_end)` -> `[start, to_end)`.
fn map_offset(offset: u64, start: u64, from_end: u64, to_end: u64) -> u64 {
    if offset <= start {
        offset
    } else if offset >= from_end {
        offset.saturating_sub(from_end).saturating_add(to_end)
    } else {
        to_end
    }
}
