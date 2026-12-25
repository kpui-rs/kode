// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded, coalescing, group-aware undo/redo history with `saved_version` dirty tracking.
//!
//! Models a deterministic versioned transaction stack with:
//! - a configurable typing merge window (default `1000 ms`);
//! - a strict `64 MiB` byte budget that evicts oldest entries while always preserving the latest;
//! - nested transaction grouping (`begin_group` / `end_group`);
//! - explicit `sealed` boundaries after save, undo, redo, or clear;
//! - `provisional` speculative edits that can be cleanly rolled back.

#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use crate::SelectionSet;
use crate::undo::Edit;

/// Default interval inside which sequential unsealed edits merge into one undo unit (`1000 ms`).
pub const DEFAULT_MERGE_WINDOW: Duration = Duration::from_millis(1000);

/// Maximum retained undo-stack memory estimate (`64 MiB`).
pub const MAX_UNDO_BYTES: usize = 64 * 1024 * 1024;

/// One recorded reversible transaction in [`GroupedHistory`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryTransaction {
    version: u64,
    forward: Vec<Edit>,
    inverse: Vec<Edit>,
    before_selection: Option<SelectionSet>,
    after_selection: Option<SelectionSet>,
    estimated_bytes: usize,
    committed_at: Instant,
}

impl HistoryTransaction {
    /// Returns the monotonic version assigned to this transaction.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Returns forward edits in original order.
    #[must_use]
    pub fn forward(&self) -> &[Edit] {
        &self.forward
    }

    /// Returns inverse edits in original order.
    #[must_use]
    pub fn inverse(&self) -> &[Edit] {
        &self.inverse
    }

    /// Returns the pre-edit selection snapshot, if provided.
    #[must_use]
    pub const fn before_selection(&self) -> Option<&SelectionSet> {
        self.before_selection.as_ref()
    }

    /// Returns the post-edit selection snapshot, if provided.
    #[must_use]
    pub const fn after_selection(&self) -> Option<&SelectionSet> {
        self.after_selection.as_ref()
    }

    /// Returns the conservative memory estimate charged to the byte budget.
    #[must_use]
    pub const fn estimated_bytes(&self) -> usize {
        self.estimated_bytes
    }
}

/// Outcome returned when stepping backward (`undo`) or forward (`redo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryStep {
    /// Edits the caller should apply to reach `version`.
    pub edits: Vec<Edit>,
    /// Target selection snapshot after applying `edits`.
    pub selection: Option<SelectionSet>,
    /// Resulting document history version.
    pub version: u64,
    /// Whether the document differs from the last saved version after this step.
    pub is_dirty: bool,
}

#[derive(Debug)]
struct ProvisionalState {
    start_next_version: u64,
    start_undo_len: usize,
    saved_redo: Vec<HistoryTransaction>,
    saved_sealed: bool,
    saved_grouped: bool,
}

/// Versioned undo/redo stack enforcing merge windows, nesting groups, and a byte cap.
#[derive(Debug)]
pub struct GroupedHistory {
    undo: Vec<HistoryTransaction>,
    redo: Vec<HistoryTransaction>,
    undo_bytes: usize,
    base_version: u64,
    next_version: u64,
    saved_version: Option<u64>,
    merge_window: Duration,
    max_bytes: usize,
    sealed: bool,
    group_depth: u32,
    grouped: bool,
    provisional: Option<Box<ProvisionalState>>,
}

impl Default for GroupedHistory {
    fn default() -> Self {
        Self::new(DEFAULT_MERGE_WINDOW, MAX_UNDO_BYTES)
    }
}

impl GroupedHistory {
    /// Creates an empty history where baseline version `0` starts clean (saved).
    #[must_use]
    pub const fn new(merge_window: Duration, max_bytes: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            undo_bytes: 0,
            base_version: 0,
            next_version: 0,
            saved_version: Some(0),
            merge_window,
            max_bytes,
            sealed: false,
            group_depth: 0,
            grouped: false,
            provisional: None,
        }
    }

    /// Returns the active document version (`base_version` when undo stack is empty).
    #[must_use]
    pub fn version(&self) -> u64 {
        self.undo.last().map_or(self.base_version, |t| t.version)
    }

    /// Returns `true` when undo or redo entries exist.
    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.undo.is_empty() || !self.redo.is_empty()
    }

    /// Returns `true` when the active version does not match the last saved version.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.saved_version != Some(self.version())
    }

    /// Returns the currently saved version, or `None` if unsaved or evicted.
    #[must_use]
    pub const fn saved_version(&self) -> Option<u64> {
        self.saved_version
    }

    /// Returns the total estimated bytes currently held by the undo stack.
    #[must_use]
    pub const fn undo_bytes(&self) -> usize {
        self.undo_bytes
    }

    /// Returns the number of undoable transactions.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Returns the number of redoable transactions.
    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Marks the active version as saved and seals the stack so the next edit starts fresh.
    pub fn mark_saved(&mut self) {
        self.saved_version = Some(self.version());
        self.sealed = true;
    }

    /// Marks the document as unsaved with no clean undo target (e.g., recovered draft).
    pub fn mark_unsaved(&mut self) {
        self.saved_version = None;
        self.sealed = true;
    }

    /// Seals the top transaction so the next edit never merges into it.
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// Starts a nested transaction group; the first edit inside opens one new undo unit.
    pub fn begin_group(&mut self) {
        if self.group_depth == 0 {
            self.grouped = false;
        }
        self.group_depth = self.group_depth.saturating_add(1);
    }

    /// Ends one nesting level of transaction grouping and seals when returning to top level.
    pub fn end_group(&mut self) {
        if self.group_depth > 0 {
            self.group_depth -= 1;
            if self.group_depth == 0 {
                self.grouped = false;
                self.sealed = true;
            }
        }
    }

    /// Begins a speculative provisional edit session whose entries can be rolled back atomically.
    pub fn begin_provisional(&mut self) {
        if self.provisional.is_some() {
            return;
        }
        self.provisional = Some(Box::new(ProvisionalState {
            start_next_version: self.next_version,
            start_undo_len: self.undo.len(),
            saved_redo: self.redo.clone(),
            saved_sealed: self.sealed,
            saved_grouped: self.grouped,
        }));
        self.sealed = true;
    }

    /// Finalizes the active provisional session, keeping its edits as normal undo entries.
    pub fn commit_provisional(&mut self) {
        self.provisional = None;
        self.sealed = true;
    }

    /// Discards all provisional edits and restores redo/merge flags, returning rollback edits.
    pub fn rollback_provisional(&mut self) -> Vec<Edit> {
        let Some(state) = self.provisional.take() else {
            return Vec::new();
        };
        let mut rollback_edits = Vec::new();
        while self.undo.len() > state.start_undo_len {
            if let Some(entry) = self.undo.pop() {
                self.undo_bytes = self.undo_bytes.saturating_sub(entry.estimated_bytes);
                rollback_edits.extend(entry.inverse);
            }
        }
        self.next_version = state.start_next_version;
        self.redo = state.saved_redo;
        self.sealed = state.saved_sealed;
        self.grouped = state.saved_grouped;
        rollback_edits
    }

    /// Records a committed forward/inverse edit pair, merging within the active window or group.
    pub fn record(
        &mut self,
        forward: Vec<Edit>,
        inverse: Vec<Edit>,
        before_selection: Option<SelectionSet>,
        after_selection: Option<SelectionSet>,
        now: Instant,
    ) -> u64 {
        let estimated = estimate_edits_bytes(&forward).saturating_add(estimate_edits_bytes(&inverse));
        self.redo.clear();
        let can_merge = !self.sealed
            && self.undo.last().is_some_and(|top| {
                (self.group_depth > 0 && self.grouped)
                    || now.saturating_duration_since(top.committed_at) <= self.merge_window
            });
        if can_merge && let Some(top) = self.undo.last_mut() {
            top.forward.extend(forward);
            let mut merged_inverse = inverse;
            merged_inverse.append(&mut top.inverse);
            top.inverse = merged_inverse;
            top.after_selection = after_selection;
            top.estimated_bytes = top.estimated_bytes.saturating_add(estimated);
            top.committed_at = now;
            let version = top.version;
            self.undo_bytes = self.undo_bytes.saturating_add(estimated);
            self.enforce_budget();
            return version;
        }
        self.next_version = self.next_version.saturating_add(1);
        let version = self.next_version;
        self.undo.push(HistoryTransaction {
            version,
            forward,
            inverse,
            before_selection,
            after_selection,
            estimated_bytes: estimated,
            committed_at: now,
        });
        self.undo_bytes = self.undo_bytes.saturating_add(estimated);
        self.sealed = false;
        if self.group_depth > 0 {
            self.grouped = true;
        }
        self.enforce_budget();
        version
    }

    /// Pops the newest transaction onto redo and returns the inverse edits to apply.
    pub fn undo(&mut self) -> Option<HistoryStep> {
        let entry = self.undo.pop()?;
        self.undo_bytes = self.undo_bytes.saturating_sub(entry.estimated_bytes);
        let edits = entry.inverse.clone();
        let selection = entry.before_selection.clone();
        self.redo.push(entry);
        self.sealed = true;
        self.grouped = false;
        Some(HistoryStep {
            edits,
            selection,
            version: self.version(),
            is_dirty: self.is_dirty(),
        })
    }

    /// Pops the newest redo transaction onto undo and returns the forward edits to apply.
    pub fn redo(&mut self) -> Option<HistoryStep> {
        let entry = self.redo.pop()?;
        self.undo_bytes = self.undo_bytes.saturating_add(entry.estimated_bytes);
        let edits = entry.forward.clone();
        let selection = entry.after_selection.clone();
        self.undo.push(entry);
        self.sealed = true;
        self.grouped = false;
        Some(HistoryStep {
            edits,
            selection,
            version: self.version(),
            is_dirty: self.is_dirty(),
        })
    }

    /// Clears undo and redo stacks while preserving the current version as saved.
    pub fn clear(&mut self) {
        self.base_version = self.version();
        self.undo.clear();
        self.redo.clear();
        self.undo_bytes = 0;
        self.saved_version = Some(self.base_version);
        self.sealed = true;
        self.group_depth = 0;
        self.grouped = false;
        self.provisional = None;
    }

    /// Evicts oldest transactions until `undo_bytes <= max_bytes`, always keeping the latest.
    fn enforce_budget(&mut self) {
        while self.undo_bytes > self.max_bytes && self.undo.len() > 1 {
            let evicted = self.undo.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(evicted.estimated_bytes);
            if let Some(saved) = self.saved_version
                && saved < evicted.version
            {
                self.saved_version = None;
            }
            self.base_version = evicted.version;
        }
    }
}

fn estimate_edits_bytes(edits: &[Edit]) -> usize {
    edits.iter().fold(0_usize, |acc, edit| {
        acc.saturating_add(size_of::<Edit>())
            .saturating_add(edit.replacement().len())
    })
}
