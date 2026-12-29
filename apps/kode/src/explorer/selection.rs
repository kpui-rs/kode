// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-selection state model for the Explorer tree (`Click`, `Ctrl+Click`, `Shift+Click`).

use std::collections::BTreeSet;

use super::ExplorerRow;
use super::ops::selection_roots;

/// Tracks Explorer multi-selection, primary focus row, and range-selection anchor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExplorerSelection {
    selected_set: BTreeSet<String>,
    primary_selected: Option<String>,
    range_anchor: Option<String>,
}

impl ExplorerSelection {
    /// Replaces selection with a single path and resets the range anchor to it.
    pub(crate) fn select_single(&mut self, path: Option<String>) {
        self.selected_set.clear();
        match path {
            Some(p) => {
                self.selected_set.insert(p.clone());
                self.primary_selected = Some(p.clone());
                self.range_anchor = Some(p);
            }
            None => {
                self.primary_selected = None;
                self.range_anchor = None;
            }
        }
    }

    /// Toggles `path` in the selection set (`Ctrl+Click`) while updating primary and anchor.
    pub(crate) fn toggle(&mut self, path: &str) {
        if self.selected_set.contains(path) {
            self.selected_set.remove(path);
            if self.primary_selected.as_deref() == Some(path) {
                self.primary_selected = self.selected_set.iter().next_back().cloned();
            }
            if self.range_anchor.as_deref() == Some(path) {
                self.range_anchor = self.primary_selected.clone();
            }
        } else {
            let owned = path.to_owned();
            self.selected_set.insert(owned.clone());
            self.primary_selected = Some(owned.clone());
            self.range_anchor = Some(owned);
        }
    }

    /// Selects the inclusive visible row range between the current anchor and `target_path`.
    pub(crate) fn select_range(&mut self, rows: &[ExplorerRow], target_path: &str) {
        let Some(target_idx) = rows.iter().position(|r| r.path == target_path) else {
            self.select_single(Some(target_path.to_owned()));
            return;
        };
        let anchor_idx = self
            .range_anchor
            .as_deref()
            .and_then(|anchor| rows.iter().position(|r| r.path == anchor))
            .unwrap_or(target_idx);
        let (start, end) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        self.selected_set.clear();
        for row in &rows[start..=end] {
            self.selected_set.insert(row.path.clone());
        }
        if self.range_anchor.is_none() {
            self.range_anchor = Some(rows[anchor_idx].path.clone());
        }
        self.primary_selected = Some(rows[target_idx].path.clone());
    }

    /// Extends the range selection by `delta` visible rows (`Shift+Up`/`Shift+Down`).
    pub(crate) fn extend_step(&mut self, rows: &[ExplorerRow], delta: isize) -> Option<String> {
        if rows.is_empty() {
            return None;
        }
        let current_idx = self
            .primary_selected
            .as_deref()
            .and_then(|p| rows.iter().position(|r| r.path == p))
            .unwrap_or(0);
        let max_idx = rows.len() - 1;
        let next_idx = if delta < 0 {
            current_idx.saturating_sub(delta.unsigned_abs())
        } else {
            current_idx.saturating_add(delta as usize).min(max_idx)
        };
        if self.range_anchor.is_none() {
            self.range_anchor = Some(rows[current_idx].path.clone());
        }
        let target = rows[next_idx].path.clone();
        self.select_range(rows, &target);
        Some(target)
    }

    /// Selects every visible non-root row (`Ctrl+A`).
    pub(crate) fn select_all(&mut self, rows: &[ExplorerRow]) {
        self.selected_set.clear();
        let mut first = None;
        let mut last = None;
        for row in rows {
            if row.path.is_empty() {
                continue;
            }
            if first.is_none() {
                first = Some(row.path.clone());
            }
            last = Some(row.path.clone());
            self.selected_set.insert(row.path.clone());
        }
        self.range_anchor = first;
        self.primary_selected = last;
    }

    /// Clears all selected entries, primary pointer, and range anchor.
    pub(crate) fn clear(&mut self) {
        self.selected_set.clear();
        self.primary_selected = None;
        self.range_anchor = None;
    }

    /// Returns whether `path` is currently part of the selection set.
    #[must_use]
    pub(crate) fn contains(&self, path: &str) -> bool {
        self.selected_set.contains(path)
    }

    /// Returns the primary selected path (last clicked or keyboard-focused entry).
    #[must_use]
    pub(crate) fn primary(&self) -> Option<&str> {
        self.primary_selected.as_deref()
    }

    /// Returns all selected paths in deterministic lexical order.
    #[must_use]
    pub(crate) fn paths(&self) -> Vec<String> {
        self.selected_set.iter().cloned().collect()
    }

    /// Returns selected paths with descendants stripped whenever an ancestor folder is selected.
    #[must_use]
    pub(crate) fn roots(&self) -> Vec<String> {
        let all = self.paths();
        selection_roots(&all)
    }
}

impl super::ExplorerController {
    /// Toggles `path` in multi-selection (`Ctrl+Click`) and bumps `index_gen`.
    pub(crate) fn toggle_select_path(&mut self, path: &str) {
        self.selection.toggle(path);
        self.index_gen = self.index_gen.saturating_add(1);
    }

    /// Selects the inclusive row range from the anchor to `target_path` (`Shift+Click`).
    pub(crate) fn select_range_in_rows(&mut self, rows: &[ExplorerRow], target_path: &str) {
        self.selection.select_range(rows, target_path);
        self.index_gen = self.index_gen.saturating_add(1);
    }

    /// Extends multi-selection upward or downward (`Shift+Up`/`Shift+Down`).
    pub(crate) fn extend_selection_step(
        &mut self,
        rows: &[ExplorerRow],
        delta: isize,
    ) -> Option<String> {
        let primary = self.selection.extend_step(rows, delta);
        if primary.is_some() {
            self.index_gen = self.index_gen.saturating_add(1);
        }
        primary
    }

    /// Selects every visible non-root row (`Ctrl+A`).
    pub(crate) fn select_all_visible(&mut self, rows: &[ExplorerRow]) {
        self.selection.select_all(rows);
        self.index_gen = self.index_gen.saturating_add(1);
    }

    /// Returns all currently selected paths in deterministic order.
    #[must_use]
    pub(crate) fn selected_paths(&self) -> Vec<String> {
        self.selection.paths()
    }

    /// Returns selected paths deduplicated so ancestors strip covered descendants.
    #[must_use]
    pub(crate) fn selection_roots(&self) -> Vec<String> {
        self.selection.roots()
    }
}
