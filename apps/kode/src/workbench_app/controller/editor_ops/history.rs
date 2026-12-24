// @author kongweiguang
#![deny(unsafe_code)]

//! Lockstep undo/redo cursor and sibling-view selection snapshot helpers.

use std::collections::BTreeSet;

use kode_buffer::UndoTree;
use kode_core::services::{DocumentId, ViewId};

use super::super::KodeWorkbench;
use super::super::cursor::ViewCursorState;

/// One lockstep undo/redo snapshot covering the active caret and all sibling views.
#[derive(Clone, Debug)]
pub(super) struct CursorHistoryEntry {
    pub(super) before_cursor: u64,
    pub(super) after_cursor: u64,
    pub(super) before_views: Vec<(ViewId, ViewCursorState)>,
    pub(super) after_views: Vec<(ViewId, ViewCursorState)>,
}

/// Per-document undo tree paired with lockstep before/after cursor and sibling-view snapshots.
#[derive(Debug, Default)]
pub(crate) struct DocumentUndoState {
    pub(super) tree: UndoTree,
    undo_cursors: Vec<CursorHistoryEntry>,
    redo_cursors: Vec<CursorHistoryEntry>,
}

impl DocumentUndoState {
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
        }
    }

    /// Transfers one snapshot pair between undo and redo stacks on history traversal.
    pub(super) fn pop_transition(
        &mut self,
        is_undo: bool,
    ) -> Option<(u64, Vec<(ViewId, ViewCursorState)>)> {
        if is_undo {
            let pair = self.undo_cursors.pop()?;
            let result = (pair.before_cursor, pair.before_views.clone());
            self.redo_cursors.push(pair);
            Some(result)
        } else {
            let pair = self.redo_cursors.pop()?;
            let result = (pair.after_cursor, pair.after_views.clone());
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

    /// Restores captured sibling view cursor/selection states after an undo or redo step.
    pub(super) fn restore_views_for_document(
        &mut self,
        document_id: DocumentId,
        snapshot: &[(ViewId, ViewCursorState)],
    ) {
        let valid_views: BTreeSet<_> = self
            .registry
            .views_for_document(document_id)
            .into_iter()
            .collect();
        for &(view_id, state) in snapshot {
            if valid_views.contains(&view_id) {
                self.view_states.insert(view_id, state);
            }
        }
    }
}
