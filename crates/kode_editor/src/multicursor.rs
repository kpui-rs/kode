// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-cursor `SelectionSet`, bounded cursor undo/redo ring, and reverse-order atomic edits.

mod cursor_memory;
mod edit_each;
mod navigation;
mod ops;

pub use cursor_memory::{CURSOR_MEMORY_LIMIT, CursorMemory};
pub use edit_each::{EditScope, MultiCursorCommand, MultiCursorEditOptions, scope_of};

use std::collections::VecDeque;

/// Maximum number of cursor-selection snapshots kept in the cursor undo/redo ring.
pub const MAX_CURSOR_HISTORY: usize = 256;
/// Safety ceiling on cursors created by `Ctrl+Alt+Shift+J` (select all occurrences).
pub const MAX_MULTI_CURSORS: usize = 10_000;

/// Stable identifier assigned to one cursor within a `SelectionSet`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CursorId(pub u64);

/// One directed byte-offset selection (`anchor` -> `head`) with sticky vertical visual column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorRange {
    pub id: CursorId,
    pub anchor: usize,
    pub head: usize,
    pub preferred_x_px: Option<f32>,
}

impl CursorRange {
    /// Creates a collapsed caret range at `offset`.
    #[must_use]
    pub const fn caret(id: CursorId, offset: usize) -> Self {
        Self {
            id,
            anchor: offset,
            head: offset,
            preferred_x_px: None,
        }
    }

    /// Creates a directed selection range from `anchor` to `head`.
    #[must_use]
    pub const fn new(id: CursorId, anchor: usize, head: usize) -> Self {
        Self {
            id,
            anchor,
            head,
            preferred_x_px: None,
        }
    }

    /// Inclusive start byte offset in ascending order.
    #[must_use]
    pub const fn start(&self) -> usize {
        if self.anchor <= self.head {
            self.anchor
        } else {
            self.head
        }
    }

    /// Exclusive end byte offset in ascending order.
    #[must_use]
    pub const fn end(&self) -> usize {
        if self.anchor <= self.head {
            self.head
        } else {
            self.anchor
        }
    }

    /// Returns `true` when this cursor has no selected span.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// Returns `true` when `head` precedes `anchor`.
    #[must_use]
    pub const fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// Returns the ordered `(start, end)` byte range.
    #[must_use]
    pub const fn ordered(&self) -> (usize, usize) {
        (self.start(), self.end())
    }
}

/// Snapshot of cursor selections stored inside the bounded cursor-only undo/redo ring.
#[derive(Clone, Debug, PartialEq)]
pub struct CursorSnapshot {
    pub selections: Vec<CursorRange>,
    pub primary_idx: usize,
}

/// One byte replacement emitted during a reverse-order multi-cursor edit batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomicTextEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// Output of one atomic multi-cursor edit transaction suitable for a single `UndoGroup`.
#[derive(Clone, Debug, PartialEq)]
pub struct MultiCursorEditOutcome {
    pub text: String,
    pub edits: Vec<AtomicTextEdit>,
    pub before: CursorSnapshot,
    pub after: CursorSnapshot,
}

/// Sorted, non-overlapping multi-cursor set with a 256-step cursor-only undo/redo ring.
#[derive(Clone, Debug)]
pub struct SelectionSet {
    pub(super) selections: Vec<CursorRange>,
    pub(super) primary_idx: usize,
    pub(super) next_id: u64,
    cursor_undo: VecDeque<CursorSnapshot>,
    cursor_redo: VecDeque<CursorSnapshot>,
}

impl Default for SelectionSet {
    fn default() -> Self {
        Self::single(0)
    }
}

impl PartialEq for SelectionSet {
    fn eq(&self, other: &Self) -> bool {
        self.selections == other.selections && self.primary_idx == other.primary_idx
    }
}

impl SelectionSet {
    /// Creates a `SelectionSet` containing one collapsed caret at `offset`.
    #[must_use]
    pub fn single(offset: usize) -> Self {
        Self {
            selections: vec![CursorRange::caret(CursorId(1), offset)],
            primary_idx: 0,
            next_id: 2,
            cursor_undo: VecDeque::new(),
            cursor_redo: VecDeque::new(),
        }
    }

    /// Creates a normalized `SelectionSet` from arbitrary ranges, falling back to caret `0`.
    #[must_use]
    pub fn from_ranges(ranges: Vec<(usize, usize)>, primary_hint: usize) -> Self {
        if ranges.is_empty() {
            return Self::single(0);
        }
        let mut set = Self {
            selections: Vec::with_capacity(ranges.len()),
            primary_idx: 0,
            next_id: 1,
            cursor_undo: VecDeque::new(),
            cursor_redo: VecDeque::new(),
        };
        let mut primary_id = CursorId(1);
        for (idx, (anchor, head)) in ranges.into_iter().enumerate() {
            let id = set.alloc_id();
            if idx == primary_hint {
                primary_id = id;
            }
            set.selections.push(CursorRange::new(id, anchor, head));
        }
        set.normalize(primary_id);
        set
    }

    /// Returns the sorted, non-overlapping selections slice.
    #[must_use]
    pub fn selections(&self) -> &[CursorRange] {
        &self.selections
    }

    /// Returns the index of the primary cursor.
    #[must_use]
    pub const fn primary_idx(&self) -> usize {
        self.primary_idx
    }

    /// Returns the primary cursor range.
    #[must_use]
    pub fn primary(&self) -> CursorRange {
        self.selections
            .get(self.primary_idx)
            .copied()
            .unwrap_or_else(|| CursorRange::caret(CursorId(1), 0))
    }

    /// Returns the number of active cursors.
    #[must_use]
    pub fn len(&self) -> usize {
        self.selections.len()
    }

    /// Returns whether the set holds no cursors (in practice always `false`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.selections.is_empty()
    }

    /// Captures the current selection layout as a lightweight snapshot.
    #[must_use]
    pub fn snapshot(&self) -> CursorSnapshot {
        CursorSnapshot {
            selections: self.selections.clone(),
            primary_idx: self.primary_idx,
        }
    }

    /// Restores a snapshot directly (used by document undo rollback).
    pub fn restore(&mut self, snapshot: CursorSnapshot) {
        if snapshot.selections.is_empty() {
            return;
        }
        let max_id = snapshot.selections.iter().map(|c| c.id.0).max().unwrap_or(0);
        self.next_id = self.next_id.max(max_id.saturating_add(1));
        self.selections = snapshot.selections;
        self.primary_idx = snapshot.primary_idx.min(self.selections.len() - 1);
    }

    /// Adds a directed selection, merging any overlapping or adjacent ranges.
    pub fn add_range(&mut self, anchor: usize, head: usize) -> CursorId {
        self.push_undo();
        let id = self.alloc_id();
        self.selections.push(CursorRange::new(id, anchor, head));
        self.normalize(id);
        id
    }

    /// `Alt+Click`: removes an existing cursor at `offset` (keeping >= 1) or adds one.
    pub fn toggle_cursor_at(&mut self, offset: usize) -> bool {
        if let Some(pos) = self
            .selections
            .iter()
            .position(|c| c.is_empty() && c.head == offset)
        {
            if self.selections.len() == 1 {
                return false;
            }
            self.push_undo();
            self.selections.remove(pos);
            if self.primary_idx >= self.selections.len() {
                self.primary_idx = self.selections.len() - 1;
            }
            return true;
        }
        let _ = self.add_range(offset, offset);
        true
    }

    /// `Alt+Shift+J`: drops the most recently added secondary cursor (keeping >= 1).
    pub fn remove_last(&mut self) -> bool {
        if self.selections.len() <= 1 {
            return false;
        }
        self.push_undo();
        let newest_pos = self
            .selections
            .iter()
            .enumerate()
            .max_by_key(|(_, c)| c.id.0)
            .map_or(self.selections.len() - 1, |(idx, _)| idx);
        self.selections.remove(newest_pos);
        if self.primary_idx >= self.selections.len() {
            self.primary_idx = self.selections.len() - 1;
        }
        true
    }

    /// `Esc`: collapses all secondary cursors down to the primary cursor.
    pub fn collapse_to_primary(&mut self) -> bool {
        if self.selections.len() <= 1 {
            return false;
        }
        self.push_undo();
        let primary = self.primary();
        self.selections.clear();
        self.selections.push(primary);
        self.primary_idx = 0;
        true
    }

    /// Undoes only the last selection change without mutating document text.
    pub fn undo_cursor(&mut self) -> bool {
        let Some(prev) = self.cursor_undo.pop_back() else {
            return false;
        };
        let current = self.snapshot();
        Self::push_bounded(&mut self.cursor_redo, current);
        self.restore(prev);
        true
    }

    /// Redoes only the last undone selection change without mutating document text.
    pub fn redo_cursor(&mut self) -> bool {
        let Some(next) = self.cursor_redo.pop_back() else {
            return false;
        };
        let current = self.snapshot();
        Self::push_bounded(&mut self.cursor_undo, current);
        self.restore(next);
        true
    }

    pub(super) fn alloc_id(&mut self) -> CursorId {
        let id = CursorId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub(super) fn push_undo(&mut self) {
        let snap = self.snapshot();
        Self::push_bounded(&mut self.cursor_undo, snap);
        self.cursor_redo.clear();
    }

    fn push_bounded(ring: &mut VecDeque<CursorSnapshot>, snap: CursorSnapshot) {
        if ring.len() >= MAX_CURSOR_HISTORY {
            let _ = ring.pop_front();
        }
        ring.push_back(snap);
    }

    /// Sorts by `(start, end)` and merges overlapping or duplicate selections.
    pub(super) fn normalize(&mut self, primary_id: CursorId) {
        self.selections.sort_by_key(|c| (c.start(), c.end(), c.id));
        let mut out: Vec<CursorRange> = Vec::with_capacity(self.selections.len());
        let mut target_primary_idx = 0usize;
        for cursor in self.selections.drain(..) {
            if let Some(prev) = out.last_mut() {
                let overlaps = cursor.start() < prev.end()
                    || (cursor.start() == prev.end() && (cursor.is_empty() || prev.is_empty()));
                if overlaps {
                    let merged_start = prev.start().min(cursor.start());
                    let merged_end = prev.end().max(cursor.end());
                    let is_primary = cursor.id == primary_id || prev.id == primary_id;
                    let keep_id = if cursor.id == primary_id { cursor.id } else { prev.id };
                    let reversed = if cursor.id == primary_id {
                        cursor.is_reversed()
                    } else {
                        prev.is_reversed()
                    };
                    prev.id = keep_id;
                    (prev.anchor, prev.head) = if reversed {
                        (merged_end, merged_start)
                    } else {
                        (merged_start, merged_end)
                    };
                    if is_primary {
                        target_primary_idx = out.len() - 1;
                    }
                    continue;
                }
            }
            if cursor.id == primary_id {
                target_primary_idx = out.len();
            }
            out.push(cursor);
        }
        self.selections = out;
        self.primary_idx = target_primary_idx.min(self.selections.len().saturating_sub(1));
    }
}
