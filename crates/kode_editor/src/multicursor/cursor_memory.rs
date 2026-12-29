// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded 50-step revision-guarded cursor undo/redo memory (`Ctrl+U` / `Ctrl+Shift+U`).

use std::collections::VecDeque;

use super::CursorSnapshot;

/// Maximum number of cursor selection states retained for `Ctrl+U` cursor undo.
pub const CURSOR_MEMORY_LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq)]
struct RevisionedCursorState {
    snapshot: CursorSnapshot,
    revision: u64,
}

/// Revision-aware cursor history ring matching `ref/winc`'s 50-step `CursorMemory`.
///
/// Entries recorded against an older document revision are automatically skipped during
/// undo/redo so cursor restoration never jumps to stale byte offsets after text edits.
#[derive(Clone, Debug, Default)]
pub struct CursorMemory {
    undo: VecDeque<RevisionedCursorState>,
    redo: VecDeque<RevisionedCursorState>,
}

impl CursorMemory {
    /// Creates an empty 50-step cursor history.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
        }
    }

    /// Records `snapshot` at `revision`, ignoring consecutive duplicates and clearing redo.
    pub fn record(&mut self, snapshot: CursorSnapshot, revision: u64) {
        let entry = RevisionedCursorState { snapshot, revision };
        if self.undo.back() == Some(&entry) {
            return;
        }
        if self.undo.len() >= CURSOR_MEMORY_LIMIT {
            let _ = self.undo.pop_front();
        }
        self.undo.push_back(entry);
        self.redo.clear();
    }

    /// Steps backward (`Ctrl+U`) to the most recent distinct snapshot matching `revision`.
    pub fn undo(&mut self, current: CursorSnapshot, revision: u64) -> Option<CursorSnapshot> {
        step_ring(&mut self.undo, &mut self.redo, current, revision)
    }

    /// Steps forward (`Ctrl+Shift+U`) to the next undone snapshot matching `revision`.
    pub fn redo(&mut self, current: CursorSnapshot, revision: u64) -> Option<CursorSnapshot> {
        step_ring(&mut self.redo, &mut self.undo, current, revision)
    }

    /// Clears all recorded undo and redo cursor states.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Returns the number of snapshots currently stored in the undo ring.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Returns the number of snapshots currently stored in the redo ring.
    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }
}

fn step_ring(
    from: &mut VecDeque<RevisionedCursorState>,
    to: &mut VecDeque<RevisionedCursorState>,
    current: CursorSnapshot,
    revision: u64,
) -> Option<CursorSnapshot> {
    let current_state = RevisionedCursorState {
        snapshot: current,
        revision,
    };
    while let Some(candidate) = from.pop_back() {
        if candidate.revision != revision || candidate == current_state {
            continue;
        }
        if to.len() >= CURSOR_MEMORY_LIMIT {
            let _ = to.pop_front();
        }
        to.push_back(current_state);
        return Some(candidate.snapshot);
    }
    None
}
