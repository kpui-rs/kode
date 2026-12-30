// @author kongweiguang
#![deny(unsafe_code)]

//! Lockstep undo/redo cursor and sibling-view selection snapshot helpers.

use std::collections::{BTreeMap, BTreeSet};

use kode_buffer::history::{DEFAULT_MERGE_WINDOW, GroupedHistory, MAX_UNDO_BYTES};
use kode_buffer::{ByteOffset, Edit as HistoryEdit, UndoTree};
use kode_core::services::{DocumentId, ViewId};
use kode_editor::multicursor::CursorSnapshot;

use super::super::KodeWorkbench;
use super::super::cursor::ViewCursorState;
use super::multicursor_ops::ViewMultiCursor;
use crate::workbench_app::editor::EditDelta;

/// Undo coalescing policy applied to a single tracked edit transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CoalescePolicy {
    Coalesce,
    Break,
    NonCoalescing,
}

/// One lockstep undo/redo snapshot covering the active caret, edit delta, and all sibling views.
#[derive(Clone, Debug)]
pub(super) struct CursorHistoryEntry {
    pub(super) before_cursor: u64,
    pub(super) after_cursor: u64,
    pub(super) edit_start: u64,
    pub(super) edit_old_end: u64,
    pub(super) edit_new_end: u64,
    pub(super) deltas: Vec<EditDelta>,
    pub(super) before_views: Vec<(ViewId, ViewCursorState)>,
    pub(super) after_views: Vec<(ViewId, ViewCursorState)>,
    pub(super) before_mc: Option<(ViewId, CursorSnapshot)>,
    pub(super) after_mc: Option<(ViewId, CursorSnapshot)>,
}

/// Returned history step payload used to restore/transform all owning views on undo or redo.
pub(super) struct HistoryStepRestore {
    pub(super) cursor: u64,
    pub(super) edit_start: u64,
    pub(super) edit_from_end: u64,
    pub(super) edit_to_end: u64,
    pub(super) forward_deltas: Vec<EditDelta>,
    pub(super) views: Vec<(ViewId, ViewCursorState)>,
    pub(super) mc: Option<(ViewId, CursorSnapshot)>,
}

/// Per-document undo tree paired with lockstep before/after cursor snapshots, per-view
/// `SelectionSet` + `CursorMemory`, and a `GroupedHistory` (`1000ms` merge window, `64 MiB` cap).
#[derive(Debug)]
pub(crate) struct DocumentUndoState {
    pub(super) tree: UndoTree,
    grouped: GroupedHistory,
    undo_cursors: Vec<CursorHistoryEntry>,
    redo_cursors: Vec<CursorHistoryEntry>,
    provisional_cursors: Option<(Vec<CursorHistoryEntry>, Vec<CursorHistoryEntry>)>,
    pub(super) multicursor: BTreeMap<ViewId, ViewMultiCursor>,
}

impl Default for DocumentUndoState {
    /// Creates an empty undo state with `DEFAULT_MERGE_WINDOW` (`1000ms`) and `MAX_UNDO_BYTES` (`64 MiB`).
    fn default() -> Self {
        Self {
            tree: UndoTree::new(),
            grouped: GroupedHistory::new(DEFAULT_MERGE_WINDOW, MAX_UNDO_BYTES),
            undo_cursors: Vec::new(),
            redo_cursors: Vec::new(),
            provisional_cursors: None,
            multicursor: BTreeMap::new(),
        }
    }
}

impl DocumentUndoState {
    /// Executes one tracked single-edit transaction with explicit undo coalescing policy.
    pub(super) fn apply_single_to_buffer(
        &mut self,
        buffer: &mut kode_buffer::TextBuffer,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
        policy: CoalescePolicy,
    ) -> Result<bool, String> {
        if policy != CoalescePolicy::Coalesce {
            self.tree.break_coalescing();
            self.seal_merge();
        }
        let tx = kode_buffer::EditTransaction::single(buffer.revision(), start, end, replacement);
        let res = if policy == CoalescePolicy::NonCoalescing {
            self.tree.commit_atomic_non_coalescing(buffer, tx)
        } else {
            self.tree.apply(buffer, tx)
        };
        match res {
            Ok(()) => Ok(false),
            Err(kode_buffer::BufferError::StaleHistory) => {
                let mut fresh = UndoTree::new();
                let retry_tx =
                    kode_buffer::EditTransaction::single(buffer.revision(), start, end, replacement);
                let retry_res = if policy == CoalescePolicy::NonCoalescing {
                    fresh.commit_atomic_non_coalescing(buffer, retry_tx)
                } else {
                    fresh.apply(buffer, retry_tx)
                };
                retry_res.map_err(|error| format!("document edit was rejected: {error}"))?;
                self.tree = fresh;
                Ok(true)
            }
            Err(error) => Err(format!("document edit was rejected: {error}")),
        }
    }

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
            last.after_mc = step.after_mc;
            last.edit_new_end = step.edit_new_end;
            last.deltas.extend(step.deltas);
        }
    }

    /// Enters a provisional undo scope so subsequent edits can be discarded with zero residue.
    pub(crate) fn begin_provisional(&mut self) {
        if self.provisional_cursors.is_some() {
            return;
        }
        self.provisional_cursors = Some((self.undo_cursors.clone(), self.redo_cursors.clone()));
        self.tree.begin_provisional();
    }

    /// Reports whether a provisional undo scope is currently active.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn in_provisional(&self) -> bool {
        self.tree.in_provisional()
    }

    /// Finalizes a provisional undo scope, keeping applied edits as ordinary undo history.
    pub(crate) fn commit_provisional(&mut self) {
        self.provisional_cursors = None;
        self.tree.commit_provisional();
    }

    /// Reverts every edit applied since `begin_provisional` and restores cursor snapshots.
    pub(crate) fn rollback_provisional(
        &mut self,
        buffer: &mut kode_buffer::TextBuffer,
    ) -> Result<bool, String> {
        let rolled = self
            .tree
            .rollback_provisional(buffer)
            .map_err(|error| format!("provisional rollback rejected: {error}"))?;
        if let Some((undo, redo)) = self.provisional_cursors.take() {
            self.undo_cursors = undo;
            self.redo_cursors = redo;
        }
        Ok(rolled)
    }

    /// Applies `primary` and folds `additional` edit batches into the same undo step via
    /// `UndoTree::amend_last_transaction` so a single `Ctrl+Z` reverts both cleanly.
    pub(crate) fn apply_and_amend_transaction(
        &mut self,
        buffer: &mut kode_buffer::TextBuffer,
        primary: kode_buffer::EditTransaction,
        additional: Vec<Vec<kode_buffer::Edit>>,
    ) -> Result<bool, String> {
        self.tree.break_coalescing();
        self.seal_merge();
        let reset_history = match self.tree.apply(buffer, primary.clone()) {
            Ok(()) => false,
            Err(kode_buffer::BufferError::StaleHistory) => {
                let mut fresh = UndoTree::new();
                fresh
                    .apply(buffer, primary)
                    .map_err(|e| format!("primary completion edit rejected: {e}"))?;
                self.tree = fresh;
                true
            }
            Err(error) => return Err(format!("primary completion edit rejected: {error}")),
        };
        for edits in additional {
            let synced = kode_buffer::EditTransaction::new(buffer.revision(), edits, None, None);
            self.tree
                .amend_last_transaction(buffer, synced)
                .map_err(|e| format!("additional completion edit rejected: {e}"))?;
        }
        if reset_history {
            self.undo_cursors.clear();
        }
        self.redo_cursors.clear();
        Ok(reset_history)
    }

    /// Marks the active document version as saved and seals the `1000ms` merge window.
    pub(crate) fn mark_saved(&mut self) {
        self.tree.break_coalescing();
        self.grouped.mark_saved();
    }

    /// Seals the active `GroupedHistory` merge window so the next edit begins a fresh group.
    pub(crate) fn seal_merge(&mut self) {
        self.grouped.seal();
    }

    /// Records one committed edit in `GroupedHistory` honoring the `1000ms` merge window and
    /// `64 MiB` byte budget.
    pub(crate) fn record_grouped_edit(&mut self, start: u64, end: u64, replacement: &str) {
        let fwd = vec![HistoryEdit::new(
            ByteOffset(start),
            ByteOffset(end),
            replacement.to_owned(),
        )];
        let inv = vec![HistoryEdit::new(
            ByteOffset(start),
            ByteOffset(start.saturating_add(replacement.len() as u64)),
            String::new(),
        )];
        let _ = self
            .grouped
            .record(fwd, inv, None, None, std::time::Instant::now());
    }

    /// Returns the `GroupedHistory` undo transaction count.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn grouped_undo_len(&self) -> usize {
        self.grouped.undo_len()
    }

    /// Returns whether `GroupedHistory` considers the document dirty relative to last save.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_grouped_dirty(&self) -> bool {
        self.grouped.is_dirty()
    }

    /// Records the post-edit cursor/selection snapshot for `view_id` on the newest undo entry.
    pub(super) fn update_last_after_view_state(
        &mut self,
        view_id: ViewId,
        state: ViewCursorState,
    ) {
        if let Some(last) = self.undo_cursors.last_mut() {
            last.after_cursor = state.offset;
            if let Some((_, existing)) = last.after_views.iter_mut().find(|(id, _)| *id == view_id) {
                *existing = state;
            } else {
                last.after_views.push((view_id, state));
            }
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
                forward_deltas: pair.deltas.clone(),
                views: pair.before_views.clone(),
                mc: pair.before_mc.clone(),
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
                forward_deltas: pair.deltas.clone(),
                views: pair.after_views.clone(),
                mc: pair.after_mc.clone(),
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
        if let Some((mc_view, snapshot)) = &restore.mc
            && let Some(entry) = self.undo_history.get_mut(&document_id)
        {
            let slot = entry.multicursor.entry(*mc_view).or_default();
            slot.set.restore(snapshot.clone());
            let primary = slot.set.primary();
            if let Some(vs) = self.view_states.get_mut(mc_view) {
                vs.offset = primary.head as u64;
                vs.selection_anchor = (!primary.is_empty()).then_some(primary.anchor as u64);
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

/// Computes the 0-based inclusive line range targeted by a line-move or comment command.
pub(super) fn active_line_range(
    buffer: &kode_buffer::TextBuffer,
    state: ViewCursorState,
) -> (u64, u64) {
    let Some((sel_start, sel_end)) = state.selection_range() else {
        let line = buffer
            .offset_to_line_col(ByteOffset(state.offset))
            .map_or(0, |pos| pos.line);
        return (line, line);
    };
    let start_line = buffer
        .offset_to_line_col(ByteOffset(sel_start))
        .map_or(0, |pos| pos.line);
    let end_pos = buffer.offset_to_line_col(ByteOffset(sel_end)).ok();
    let end_line = match end_pos {
        Some(pos) if pos.line > start_line && pos.byte_column == 0 => pos.line - 1,
        Some(pos) => pos.line,
        None => start_line,
    };
    (start_line, end_line)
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

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
