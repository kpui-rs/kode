// @author kongweiguang

//! Diff viewer lifecycle, layout, whitespace, fold, and navigation controller methods.

mod async_open;
mod view_ext;

use std::io::Read;
use std::path::Path;
use std::time::Instant;

use kode_buffer::DocumentRevision;
use kode_git::diff_engine::{RepoDiffRequest, compute_repo_diff_document_with_request};
use kode_git::{
    DiffCompareMode, DiffDocument, DiffSummaryReason, DiffViewLayout, DiffWhitespacePolicy,
    HunkId, RepositoryRevision, compute_visible_connectors,
};

pub(super) use self::async_open::DiffOpenPayload;

pub(crate) use self::view_ext::DIFF_HORIZONTAL_SCROLL_COLS;
pub(super) use self::view_ext::DiffViewViewportState;
use self::view_ext::localized_diff_sides_for;

use super::hunk_ops::WorktreePublishOutcome;
use super::{DiffViewData, GitLogController};
use crate::theme::metrics::TOP_BAR;
use crate::workbench_app::emit::diff::unified::{visual_row_count_wrapped, visual_row_offset};
use crate::workbench_app::shell_state::{
    DIFF_TOOLBAR_HEIGHT_PX, DrawerMode, STATUSBAR_HEIGHT_PX, TABBAR_HEIGHT_PX,
    VERTICAL_CHROME_GAPS_PX, split_bottom_height,
};

/// Single source of truth for diff content rows, half-panes, gutters, and fold bars.
pub(crate) const DIFF_ROW_HEIGHT_PX: f64 = 21.0;
/// Single source of truth for the Side-by-Side revision header bar height.
pub(crate) const DIFF_HEADER_HEIGHT_PX: f64 = 24.0;
/// Fallback viewport row budget before the first frame supplies live viewport dimensions.
pub(crate) const DEFAULT_DIFF_VISIBLE_ROWS: usize = 34;

/// Computes the measured visible diff row budget from viewport height, drawer mode, and layout.
pub(crate) fn visible_diff_rows(
    viewport_height: f32,
    drawer: DrawerMode,
    layout: DiffViewLayout,
) -> usize {
    if !viewport_height.is_finite() {
        return 1;
    }
    let bottom_h = if drawer == DrawerMode::Split {
        split_bottom_height(viewport_height, true)
    } else {
        0.0
    };
    let header_overhead = match layout {
        DiffViewLayout::SideBySide => DIFF_HEADER_HEIGHT_PX as f32 + 1.0,
        DiffViewLayout::TopBottom => (DIFF_ROW_HEIGHT_PX as f32) * 2.0 + 4.0,
        DiffViewLayout::Unified => 0.0,
    };
    let reserved = TOP_BAR + STATUSBAR_HEIGHT_PX + TABBAR_HEIGHT_PX + DIFF_TOOLBAR_HEIGHT_PX
        + VERTICAL_CHROME_GAPS_PX + bottom_h + header_overhead;
    let available = (viewport_height - reserved).max(DIFF_ROW_HEIGHT_PX as f32);
    let total = (available as f64 / DIFF_ROW_HEIGHT_PX).floor().max(1.0) as usize;
    match layout {
        DiffViewLayout::SideBySide | DiffViewLayout::Unified => total,
        DiffViewLayout::TopBottom => (total / 2).max(1),
    }
}

/// Computes the maximum legal top-row offset so the diff surface never scrolls into blank space.
pub(crate) const fn max_diff_scroll_row(total_rows: usize, visible_rows: usize) -> usize {
    let page = if visible_rows == 0 { 1 } else { visible_rows };
    total_rows.saturating_sub(page)
}

/// Mirrors `kode_git`'s detailed diff ceiling so large worktree files fall back before reading all bytes.
const MAX_WORKTREE_DIFF_BYTES: u64 = 16 * 1024 * 1024;
const BINARY_PROBE_BYTES: usize = 8 * 1024;

/// Returns a lightweight summary `DiffDocument` for binary or oversized worktree files so
/// `kode_git::repo_diff` never reads huge untracked payloads into memory on the UI thread.
fn probe_worktree_summary_doc(
    repo_root: &Path, snapshot_id: u64, rel_path: &str, mode: &DiffCompareMode, policy: DiffWhitespacePolicy,
) -> Option<DiffDocument> {
    if !matches!(mode, DiffCompareMode::IndexVsWorktree | DiffCompareMode::HeadVsWorktree) { return None; }
    let norm = rel_path.replace('\\', "/");
    let trimmed = norm.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|s| s == "..") { return None; }
    let mut file = std::fs::File::open(repo_root.join(trimmed)).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() { return None; }
    let file_len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    // Short-circuit oversized payloads from metadata alone so no file bytes are read into memory.
    let reason = if meta.len() > MAX_WORKTREE_DIFF_BYTES {
        DiffSummaryReason::TextBudgetExceeded
    } else {
        let mut probe = [0_u8; BINARY_PROBE_BYTES];
        let n = file.read(&mut probe).unwrap_or(0);
        if !probe[..n].contains(&0) { return None; }
        DiffSummaryReason::BinaryContent
    };
    let mut doc = DiffDocument::summary_only(
        snapshot_id, trimmed, mode.clone(), reason, 0, file_len,
        RepositoryRevision::new(snapshot_id), DocumentRevision::new(1),
    );
    doc.set_whitespace_policy(policy);
    Some(doc)
}

impl GitLogController {
    /// Returns whether the 1:1 Diff viewer is currently active in the center editor card.
    pub(crate) const fn is_diff_active(&self) -> bool { self.diff_doc.is_some() }

    /// Installs a standalone file-vs-file `DiffDocument` opened from CLI `kode --diff <a> <b>`.
    pub(crate) fn set_standalone_diff_doc_with_sides(&mut self, doc: DiffDocument, left: String, right: String) {
        self.e4.standalone_diff_sides = Some((left, right)); self.diff_scroll_row = 0; self.reset_diff_horizontal_scroll(); self.diff_doc = Some(doc); self.reconcile_active_hunk(None, 0);
    }

    /// Returns the currently selected visual layout for the Diff viewer.
    pub(crate) const fn diff_layout(&self) -> DiffViewLayout { self.diff_layout }

    /// Returns the active diff path and mode when a diff document is open.
    pub(crate) fn active_diff_target(&self) -> Option<(String, DiffCompareMode)> {
        self.diff_doc.as_ref().map(|doc| (doc.path().to_owned(), doc.mode().clone()))
    }

    /// Opens a worktree/index/HEAD diff inside the 1:1 Diff viewer for the supplied mode.
    pub(crate) fn open_diff_path(&mut self, path: &str, mode: DiffCompareMode) -> Result<(), String> {
        self.open_diff_path_with_old_path(path, None, mode)
    }

    /// Opens a diff document while retaining `old_path` for historical rename/copy comparisons.
    pub(crate) fn open_diff_path_with_old_path(&mut self, path: &str, old_path: Option<&str>, mode: DiffCompareMode) -> Result<(), String> {
        self.ensure_repo()?;
        let root = self.repo.as_ref().ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?.worktree_dir().to_path_buf();
        let repo = kode_git::GitCliRepo::open(&root).map_err(|e| e.to_string())?;
        self.open_diff_path_in_repo(&repo, path, old_path, mode)
    }

    pub(crate) fn open_diff_path_in_repo(
        &mut self,
        repo: &kode_git::GitCliRepo,
        path: &str,
        old_path: Option<&str>,
        mode: DiffCompareMode,
    ) -> Result<(), String> {
        let started = Instant::now();
        self.diff_snapshot_seq = self.diff_snapshot_seq.saturating_add(1);
        let policy = if self.ignore_whitespace { DiffWhitespacePolicy::IgnoreWhitespace } else { DiffWhitespacePolicy::Exact };
        let mode = if !matches!(mode, DiffCompareMode::CommitVsParent { .. } | DiffCompareMode::Conflict | DiffCompareMode::RefVsWorktree { .. })
            && kode_git::unmerged_conflict_paths(repo).iter().any(|p| p == path) {
            DiffCompareMode::Conflict
        } else {
            mode
        };
        let console_label = match &mode {
            DiffCompareMode::RefVsWorktree { git_ref } => {
                let short: String = git_ref.chars().take(7).collect();
                format!("git diff {short}")
            }
            _ => "git diff".to_owned(),
        };
        let doc_result = probe_worktree_summary_doc(repo.worktree_dir(), self.diff_snapshot_seq, path, &mode, policy)
            .map(Ok)
            .unwrap_or_else(|| compute_repo_diff_document_with_request(repo, RepoDiffRequest {
                snapshot_id: self.diff_snapshot_seq, relative_path: path, old_relative_path: old_path,
                mode, whitespace_policy: policy,
                repository_revision: RepositoryRevision::new(self.diff_snapshot_seq),
                document_revision: DocumentRevision::new(1),
            }).map_err(|error| error.to_string()));
        match doc_result {
            Ok(doc) => {
                self.record_git_console_in_repo(Some(repo.worktree_dir()), &console_label, started, Some(0), "");
                if self.diff_file_list.is_empty() {
                    self.diff_file_list = vec![(path.to_owned(), old_path.map(ToOwned::to_owned))];
                    self.diff_file_index = 0;
                }
                self.diff_scroll_row = 0;
                self.reset_diff_horizontal_scroll();
                let is_conflict = matches!(doc.mode().side_badges(), ("CONFLICT", _) | (_, "CONFLICT"));
                let doc_path = doc.path().to_owned();
                self.async_git.diff_open_in_flight = None;
                self.e4.standalone_diff_sides = None; self.diff_doc = Some(doc); self.e4.diff_owner_repo = Some(repo.worktree_dir().to_path_buf());
                self.e4.dd14.line_selection.clear();
                self.request_diff_extras_async(&doc_path, is_conflict);
                if is_conflict { self.sync_active_merge_session(); }
                self.reconcile_active_hunk(None, 0);
                Ok(())
            }
            Err(msg) => {
                self.record_git_console_in_repo(Some(repo.worktree_dir()), &console_label, started, Some(1), &msg);
                Err(msg)
            }
        }
    }

    /// Switches the active Diff viewer comparison mode while keeping the same file open.
    pub(crate) fn switch_diff_mode(&mut self, mode: DiffCompareMode) -> Result<(), String> {
        let Some(current) = &self.diff_doc else {
            return Ok(());
        };
        let path = current.path().to_owned();
        self.open_diff_path(&path, mode)
    }

    /// Closes the 1:1 Diff viewer and restores the normal editor surface.
    pub(crate) fn close_diff(&mut self) {
        self.diff_snapshot_seq = self.diff_snapshot_seq.saturating_add(1);
        self.async_git.diff_open_in_flight = None;
        self.diff_doc = None; self.e4.standalone_diff_sides = None; self.e4.diff_owner_repo = None; self.e4.dd14.line_selection.clear();
        self.diff_active_hunk = 0;
        self.diff_active_hunk_id = None;
        self.diff_scroll_row = 0;
        self.reset_diff_horizontal_scroll();
    }

    /// Clamps `diff_scroll_row` against the live visual row count for the active layout.
    fn clamp_diff_scroll(&mut self) {
        if let Some(doc) = &self.diff_doc {
            let total = visual_row_count_wrapped(
                &doc.visible_rows(),
                self.diff_layout,
                self.diff_viewport.word_wrap,
            );
            let max_row = max_diff_scroll_row(total, self.diff_visible_rows);
            self.diff_scroll_row = self.diff_scroll_row.min(max_row);
        }
    }

    /// Switches between side-by-side, top-bottom, and unified visual layouts.
    pub(crate) fn set_diff_layout(&mut self, layout: DiffViewLayout) {
        self.diff_layout = layout;
        self.clamp_diff_scroll();
    }

    /// Toggles view-only `IgnoreWhitespace` without modifying exact patch source ranges.
    pub(crate) fn toggle_ignore_whitespace(&mut self) {
        self.ignore_whitespace = !self.ignore_whitespace;
        let policy = if self.ignore_whitespace {
            DiffWhitespacePolicy::IgnoreWhitespace
        } else {
            DiffWhitespacePolicy::Exact
        };
        let (prev_id, prev_idx) = (self.diff_active_hunk_id, self.diff_active_hunk);
        if let Some(doc) = self.diff_doc.as_mut() {
            doc.set_whitespace_policy(policy);
        }
        self.clamp_diff_scroll();
        self.reconcile_active_hunk(prev_id, prev_idx);
    }

    /// Expands or collapses one unchanged fold block while preserving viewport scroll anchor.
    pub(crate) fn toggle_diff_fold(&mut self, fold_id: u64) {
        if let Some(true) = self.expand_diff_fold(fold_id) {
            return;
        }
        let (prev_id, prev_idx) = (self.diff_active_hunk_id, self.diff_active_hunk);
        if let Some(doc) = self.diff_doc.as_mut() {
            let _ = doc.toggle_fold(fold_id);
        }
        self.clamp_diff_scroll();
        self.reconcile_active_hunk(prev_id, prev_idx);
    }

    /// Updates the measured viewport row capacity used to clamp `diff_scroll_row`.
    pub(crate) fn set_diff_viewport_rows(&mut self, rows: usize) {
        self.diff_visible_rows = rows.max(1);
        self.clamp_diff_scroll();
    }

    /// Scrolls the active diff viewport offset by `delta` visible rows, clamped to full viewports.
    pub(crate) fn scroll_diff(&mut self, delta: isize) {
        let Some(doc) = &self.diff_doc else {
            return;
        };
        let total = visual_row_count_wrapped(
            &doc.visible_rows(),
            self.diff_layout,
            self.diff_viewport.word_wrap,
        );
        let max_row = max_diff_scroll_row(total, self.diff_visible_rows);
        let next = self.diff_scroll_row.saturating_add_signed(delta);
        self.diff_scroll_row = next.min(max_row);
    }

    /// Moves the active diff hunk indicator and jumps `diff_scroll_row` to that hunk's visible row.
    pub(crate) fn step_hunk(&mut self, delta: isize) {
        let Some(doc) = &self.diff_doc else {
            return;
        };
        let visible_ids = doc.visible_hunk_ids();
        if visible_ids.is_empty() {
            self.diff_active_hunk = 0;
            self.diff_active_hunk_id = None;
            self.diff_scroll_row = 0;
            return;
        }
        let current = self
            .diff_active_hunk_id
            .and_then(|id| visible_ids.iter().position(|candidate| *candidate == id))
            .unwrap_or_else(|| self.diff_active_hunk.min(visible_ids.len() - 1));
        let next = (current as isize + delta).rem_euclid(visible_ids.len() as isize) as usize;
        self.scroll_to_hunk(next);
    }

    /// Navigates to the previous or next file in the current diff session list.
    pub(crate) fn step_file(&mut self, delta: isize) -> Result<(), String> {
        if self.diff_file_list.is_empty() {
            return Ok(());
        }
        let count = self.diff_file_list.len() as isize;
        let next = (self.diff_file_index as isize + delta).rem_euclid(count) as usize;
        self.diff_file_index = next;
        let mode = self
            .diff_doc
            .as_ref()
            .map_or(DiffCompareMode::IndexVsWorktree, |d| d.mode().clone());
        let (path, old_path) = self.diff_file_list[next].clone();
        self.open_step_diff_file(&path, old_path.as_deref(), mode)
    }

    /// Enforces `DiffCompareMode` stage safety before staging any hunk.
    pub(crate) fn validate_stage_active_hunk(&self) -> Result<(), String> {
        let Some(doc) = &self.diff_doc else {
            return Err("no active diff view".to_owned());
        };
        doc.mode()
            .validate_stage_allowed()
            .map_err(|error| error.to_string())
    }

    /// Stages the active exact hunk via a revision-checked transaction and refreshes the diff.
    #[cfg(test)]
    pub(crate) fn stage_active_hunk(&mut self) -> Result<(), String> {
        self.validate_stage_active_hunk()?;
        self.stage_hunk(None)
    }

    /// Reverts the active exact hunk (`IndexVsWorktree` worktree restore or `HeadVsIndex` unstage).
    ///
    /// Always reopens the diff projection on publication, returning any retained-backup notice.
    /// If refreshing fails after publication, the returned notice preserves both the backup path
    /// and the refresh error so callers can still refresh Git state.
    #[cfg(test)]
    pub(crate) fn revert_active_hunk(&mut self) -> Result<Option<String>, String> {
        self.revert_hunk(None)
    }

    /// Reverts the specified visible hunk (or the active hunk when `target_hunk_id` is `None`).
    pub(crate) fn revert_hunk(&mut self, target_hunk_id: Option<HunkId>) -> Result<Option<String>, String> {
        let started = Instant::now();
        let (path, mode, prev_hunk, result) = {
            self.ensure_repo()?;
        let repo = self.repo.as_ref().ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
            let Some(doc) = self.diff_doc.as_ref() else {
                return Err("no active diff view".to_owned());
            };
            let path = doc.path().to_owned();
            let mode = doc.mode().clone();
            let hunk_id = target_hunk_id.or(self.diff_active_hunk_id);
            let res = super::hunk_ops::execute_revert_hunk(repo, doc, hunk_id);
            (path, mode, self.diff_active_hunk, res)
        };
        match result {
            Ok(outcome) => Ok(self.finish_revert_outcome(started, &path, mode, prev_hunk, outcome)),
            Err(msg) => {
                self.record_console("git revert hunk", started, Some(1), &msg);
                Err(msg)
            }
        }
    }

    /// Records console telemetry, reopens the diff view, and preserves any retained-backup notice.
    pub(super) fn finish_revert_outcome(
        &mut self,
        started: Instant,
        path: &str,
        mode: DiffCompareMode,
        prev_hunk: usize,
        outcome: WorktreePublishOutcome,
    ) -> Option<String> {
        let warning = outcome.retained_backup_notice();
        let console_msg = warning.as_deref().unwrap_or("");
        self.record_console("git revert hunk", started, Some(0), console_msg);
        match self.reopen_after_hunk_mutation(path, mode, prev_hunk) {
            Ok(()) => warning,
            Err(refresh_err) => Some(match warning {
                Some(notice) => format!("{notice} (diff refresh failed: {refresh_err})"),
                None => format!("worktree updated, but diff refresh failed: {refresh_err}"),
            }),
        }
    }

    pub(super) fn reopen_after_hunk_mutation(
        &mut self,
        path: &str,
        mode: DiffCompareMode,
        prev_hunk: usize,
    ) -> Result<(), String> {
        self.open_diff_path(path, mode)?;
        self.reconcile_active_hunk(None, prev_hunk);
        if let (Some(doc), Some(active_id)) = (&self.diff_doc, self.diff_active_hunk_id)
            && let Some(logical_row) = doc.visible_hunk_row_position(active_id)
        {
            let rows = doc.visible_rows();
            self.diff_scroll_row = visual_row_offset(&rows, logical_row, self.diff_layout);
            self.clamp_diff_scroll();
        }
        Ok(())
    }

    /// Reconciles `diff_active_hunk_id` and its visible index after open, filter, fold, or mutate.
    fn reconcile_active_hunk(&mut self, preferred_id: Option<HunkId>, preferred_index: usize) {
        let Some(doc) = &self.diff_doc else {
            self.diff_active_hunk = 0;
            self.diff_active_hunk_id = None;
            return;
        };
        let visible_ids = doc.visible_hunk_ids();
        if visible_ids.is_empty() {
            self.diff_active_hunk = 0;
            self.diff_active_hunk_id = None;
            return;
        }
        if let Some(id) = preferred_id
            && let Some(idx) = visible_ids.iter().position(|candidate| *candidate == id)
        {
            self.diff_active_hunk = idx;
            self.diff_active_hunk_id = Some(id);
            return;
        }
        let idx = preferred_index.min(visible_ids.len() - 1);
        self.diff_active_hunk = idx;
        self.diff_active_hunk_id = Some(visible_ids[idx]);
    }

    /// Projects the active Diff viewer snapshot for emission with scroll anchors and connectors.
    pub(crate) fn diff_projection(&self) -> Option<DiffViewData> {
        let doc = self.diff_doc.as_ref()?;
        let vp_state = self.current_diff_viewport_state();
        let (left_badge, right_badge, left_header, right_header) = localized_diff_sides_for(doc.mode(), self.e4.standalone_diff_sides.as_ref());
        let summary_notice = doc.summary().map(|summary| {
            let reason = format!("{:?}", summary.reason);
            let args = [
                ("reason", kode_core::i18n::ArgValue::Str(&reason)),
                ("old", kode_core::i18n::ArgValue::Int(summary.old_bytes as i64)),
                ("new", kode_core::i18n::ArgValue::Int(summary.new_bytes as i64)),
            ];
            crate::workbench_app::i18n::tr_args("git-diff-summary-fallback", &args)
        });
        let rows = doc.visible_rows();
        let total_rows = visual_row_count_wrapped(&rows, self.diff_layout, vp_state.word_wrap);
        let window_rows = self.diff_visible_rows.max(1);
        let scroll_row = self.diff_scroll_row.min(max_diff_scroll_row(total_rows, window_rows));
        let (vp_top, vp_bot) = (scroll_row as f64 * DIFF_ROW_HEIGHT_PX, (scroll_row + window_rows) as f64 * DIFF_ROW_HEIGHT_PX);
        let connectors = compute_visible_connectors(&rows, DIFF_ROW_HEIGHT_PX, vp_top, vp_bot).unwrap_or_default();
        let (raw_left, raw_right) = doc.mode().side_badges();
        let is_conflict = raw_left == "CONFLICT" || raw_right == "CONFLICT";
        let extras = self.cached_diff_extras(doc.path(), is_conflict);
        let merge_session = is_conflict.then(|| self.e4.dd14.merge_sessions.get(doc.path()).cloned()).flatten();
        let selected_lines = self.e4.dd14.line_selection.selected.clone();
        let selected_line_count = selected_lines.len();
        let can_stage_lines = matches!(doc.mode(), DiffCompareMode::IndexVsWorktree | DiffCompareMode::HeadVsWorktree);
        let can_unstage_lines = matches!(doc.mode(), DiffCompareMode::HeadVsIndex | DiffCompareMode::HeadVsWorktree);
        let can_revert_lines = matches!(doc.mode(), DiffCompareMode::IndexVsWorktree);
        Some(DiffViewData {
            path: doc.path().to_owned(), left_badge, right_badge, left_header, right_header,
            layout: self.diff_layout, ignore_whitespace: self.ignore_whitespace,
            allows_stage: doc.mode().allows_stage_hunk(), allows_revert: doc.mode().allows_revert_hunk(),
            is_commit_diff: matches!(doc.mode(), DiffCompareMode::CommitVsParent { .. }),
            added_lines: doc.added_lines(), removed_lines: doc.removed_lines(),
            hunk_count: doc.visible_hunk_ids().len(), active_hunk: self.diff_active_hunk,
            file_index: self.diff_file_index, file_count: self.diff_file_list.len().max(1),
            scroll_row, scroll_col: vp_state.scroll_col, word_wrap: vp_state.word_wrap,
            total_rows, summary_notice, rows, connectors,
            left_image_bytes: extras.left_image_bytes, right_image_bytes: extras.right_image_bytes,
            conflict_base_text: extras.conflict_base_text, conflict_current_text: extras.conflict_current_text,
            conflict_incoming_text: extras.conflict_incoming_text,
            merge_session, selected_lines, selected_line_count, can_stage_lines, can_unstage_lines, can_revert_lines,
        })
    }
}

#[cfg(test)]
mod tests;
