// @author kongweiguang

//! Three-mode diff engine with snapshot-stable row IDs, folds, anchor sync, and strict mutation guards.

mod align;
mod geometry;
mod moved;
mod repo_diff;
mod types;

#[cfg(test)]
mod moved_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use kode_buffer::DocumentRevision;

use crate::diff::{DiffRow, DiffSnapshot, DiffSummary, DiffSummaryReason};
use crate::{DiffError, HunkId, RepositoryRevision};

pub use self::geometry::{
    ConnectorKind, DiffAnchorPoint, DiffConnectorBand, DiffScrollMap, compute_visible_connectors,
};
pub use self::moved::{
    MAX_MOVED_SCAN_LINES, MIN_MOVED_BLOCK_LINES, MovedBlockPair, MovedLineMask,
    detect_moved_blocks,
};
pub use self::repo_diff::{
    RepoDiffRequest, compute_repo_diff_document, compute_repo_diff_document_with_request,
};
pub use self::types::{
    DEFAULT_FOLD_CONTEXT_LINES, DiffCompareMode, DiffEngineError, DiffFoldMeta, DiffRowId,
    DiffViewLayout, DiffViewRow, DiffWhitespacePolicy, MIN_FOLD_RUN_LINES,
};

/// Immutable exact diff snapshot paired with view-only layout, folds, and scroll anchor mapping.
#[derive(Clone, Debug)]
pub struct DiffDocument {
    snapshot_id: u64,
    path: String,
    mode: DiffCompareMode,
    whitespace_policy: DiffWhitespacePolicy,
    exact_snapshot: DiffSnapshot,
    all_rows: Vec<DiffViewRow>,
    fold_entries: Vec<align::FoldRange>,
    expanded_folds: BTreeSet<u64>,
    scroll_map: DiffScrollMap,
    added_lines: u64,
    removed_lines: u64,
}

impl DiffDocument {
    /// Computes a diff document from in-memory exact source texts with snapshot-stable row IDs.
    pub fn compute(
        snapshot_id: u64,
        path: impl Into<String>,
        mode: DiffCompareMode,
        old_text: &str,
        new_text: &str,
        repository_revision: RepositoryRevision,
        document_revision: DocumentRevision,
    ) -> Result<Self, DiffEngineError> {
        let exact_snapshot =
            DiffSnapshot::compute(old_text, new_text, repository_revision, document_revision)?;
        Ok(Self::from_snapshot(
            snapshot_id,
            path.into(),
            mode,
            exact_snapshot,
            DiffWhitespacePolicy::Exact,
        ))
    }

    /// Builds a summary-only document carrying exact byte counts without allocating diff rows.
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "Mirrors DiffDocument::compute with explicit summary reason and byte counts"
    )]
    pub fn summary_only(
        snapshot_id: u64,
        path: impl Into<String>,
        mode: DiffCompareMode,
        reason: DiffSummaryReason,
        old_bytes: usize,
        new_bytes: usize,
        repository_revision: RepositoryRevision,
        document_revision: DocumentRevision,
    ) -> Self {
        let exact_snapshot = DiffSnapshot::summary_only(
            repository_revision,
            document_revision,
            reason,
            old_bytes,
            new_bytes,
        );
        Self::from_snapshot(
            snapshot_id,
            path.into(),
            mode,
            exact_snapshot,
            DiffWhitespacePolicy::Exact,
        )
    }

    /// Wraps an already computed exact `DiffSnapshot` into a foldable view document.
    #[must_use]
    pub fn from_snapshot(
        snapshot_id: u64,
        path: String,
        mode: DiffCompareMode,
        exact_snapshot: DiffSnapshot,
        whitespace_policy: DiffWhitespacePolicy,
    ) -> Self {
        let built = align::build_view_model(snapshot_id, &exact_snapshot, whitespace_policy);
        let scroll_map = geometry::build_scroll_map(&built.all_rows);
        Self {
            snapshot_id,
            path,
            mode,
            whitespace_policy,
            exact_snapshot,
            all_rows: built.all_rows,
            fold_entries: built.fold_entries,
            expanded_folds: BTreeSet::new(),
            scroll_map,
            added_lines: built.added_lines,
            removed_lines: built.removed_lines,
        }
    }

    /// Returns the snapshot identifier used to mint stable row IDs.
    #[must_use]
    pub const fn snapshot_id(&self) -> u64 {
        self.snapshot_id
    }

    /// Returns the worktree-relative file path represented by this diff document.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the active comparison mode.
    #[must_use]
    pub const fn mode(&self) -> &DiffCompareMode {
        &self.mode
    }

    /// Returns the active view-only whitespace policy.
    #[must_use]
    pub const fn whitespace_policy(&self) -> DiffWhitespacePolicy {
        self.whitespace_policy
    }

    /// Returns the exact non-ignored source snapshot used for every mutation transaction.
    #[must_use]
    pub const fn exact_snapshot(&self) -> &DiffSnapshot {
        &self.exact_snapshot
    }

    /// Returns the budget fallback summary when detailed line rows were skipped.
    #[must_use]
    pub const fn summary(&self) -> Option<DiffSummary> {
        self.exact_snapshot.summary()
    }

    /// Returns the fallback reason when the diff hit size, line, binary, or op budgets.
    #[must_use]
    pub fn summary_reason(&self) -> Option<DiffSummaryReason> {
        self.exact_snapshot.summary().map(|summary| summary.reason)
    }

    /// Returns the total added-line count under the active view policy.
    #[must_use]
    pub const fn added_lines(&self) -> u64 {
        self.added_lines
    }

    /// Returns the total removed-line count under the active view policy.
    #[must_use]
    pub const fn removed_lines(&self) -> u64 {
        self.removed_lines
    }

    /// Returns the total number of exact hunks available for navigation.
    #[must_use]
    pub fn hunk_count(&self) -> usize {
        self.exact_snapshot.hunks().len()
    }

    /// Returns metadata for every collapsible unchanged-line fold block.
    #[must_use]
    pub fn folds(&self) -> Vec<DiffFoldMeta> {
        self.fold_entries
            .iter()
            .map(|entry| DiffFoldMeta {
                fold_id: entry.fold_id,
                line_count: entry.line_count,
                expanded: self.expanded_folds.contains(&entry.fold_id),
                start_left_line: entry.start_left_line,
                start_right_line: entry.start_right_line,
            })
            .collect()
    }

    /// Returns the active piecewise linear anchor-synced scroll map.
    #[must_use]
    pub const fn scroll_map(&self) -> &DiffScrollMap {
        &self.scroll_map
    }

    /// Rebuilds the view-only projection when toggling `IgnoreWhitespace` while keeping exact data untouched.
    pub fn set_whitespace_policy(&mut self, policy: DiffWhitespacePolicy) {
        if self.whitespace_policy == policy {
            return;
        }
        self.whitespace_policy = policy;
        let built = align::build_view_model(self.snapshot_id, &self.exact_snapshot, policy);
        self.scroll_map = geometry::build_scroll_map(&built.all_rows);
        self.all_rows = built.all_rows;
        self.fold_entries = built.fold_entries;
        self.added_lines = built.added_lines;
        self.removed_lines = built.removed_lines;
    }

    /// Toggles expansion of one unchanged fold block while keeping every `DiffRowId` unchanged.
    pub fn toggle_fold(&mut self, fold_id: u64) -> Option<bool> {
        let exists = self
            .fold_entries
            .iter()
            .any(|entry| entry.fold_id == fold_id);
        if !exists {
            return None;
        }
        let expanded = if self.expanded_folds.remove(&fold_id) {
            false
        } else {
            self.expanded_folds.insert(fold_id);
            true
        };
        Some(expanded)
    }

    /// Returns the currently visible row list with collapsed fold runs replaced by fold bars.
    #[must_use]
    pub fn visible_rows(&self) -> Vec<DiffViewRow> {
        align::project_visible_rows(&self.all_rows, &self.fold_entries, &self.expanded_folds)
    }

    /// Returns the exact `HunkId`s currently visible after whitespace-policy filtering.
    #[must_use]
    pub fn visible_hunk_ids(&self) -> Vec<HunkId> {
        self.hunk_row_positions()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// Returns the visible row index for `hunk_id` when it remains visible after filtering.
    #[must_use]
    pub fn visible_hunk_row_position(&self, hunk_id: HunkId) -> Option<usize> {
        self.hunk_row_positions()
            .into_iter()
            .find_map(|(id, index)| (id == hunk_id).then_some(index))
    }

    /// Returns the visible row index of each exact hunk's first changed line for navigation.
    #[must_use]
    pub fn hunk_row_positions(&self) -> Vec<(HunkId, usize)> {
        let visible = self.visible_rows();
        let mut seen = BTreeSet::new();
        let mut positions = Vec::new();
        for (index, row) in visible.iter().enumerate() {
            if let DiffViewRow::Content {
                hunk_id: Some(id),
                whitespace_ignored: false,
                row: content,
                ..
            } = row
                && !matches!(content, DiffRow::Equal(_))
                && seen.insert(*id)
            {
                positions.push((*id, index));
            }
        }
        positions
    }

    /// Applies `Stage Hunk` against exact source text, strictly rejecting non-index compare modes.
    pub fn stage_hunk_exact(
        &self,
        hunk_id: HunkId,
        current_index_text: &str,
        actual_repo: RepositoryRevision,
        actual_doc: DocumentRevision,
        binary_file: bool,
    ) -> Result<String, DiffEngineError> {
        self.mode.validate_stage_allowed()?;
        let hunk = self
            .exact_snapshot
            .hunk(hunk_id)
            .ok_or(DiffError::Conflict { hunk: hunk_id })?;
        Ok(crate::diff::stage_hunk(
            hunk,
            current_index_text,
            self.exact_snapshot.repository_revision(),
            actual_repo,
            self.exact_snapshot.document_revision(),
            actual_doc,
            binary_file,
        )?)
    }

    /// Applies `Revert Hunk` against exact source text, strictly rejecting non-index compare modes.
    pub fn revert_hunk_exact(
        &self,
        hunk_id: HunkId,
        current_working_text: &str,
        actual_repo: RepositoryRevision,
        actual_doc: DocumentRevision,
        binary_file: bool,
    ) -> Result<String, DiffEngineError> {
        self.mode.validate_revert_allowed()?;
        let hunk = self
            .exact_snapshot
            .hunk(hunk_id)
            .ok_or(DiffError::Conflict { hunk: hunk_id })?;
        Ok(crate::diff::revert_hunk(
            hunk,
            current_working_text,
            self.exact_snapshot.repository_revision(),
            actual_repo,
            self.exact_snapshot.document_revision(),
            actual_doc,
            binary_file,
        )?)
    }
}
