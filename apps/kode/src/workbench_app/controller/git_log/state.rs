// @author kongweiguang
#![deny(unsafe_code)]

//! Persistent 3-way merge conflict sessions and diff line-level selection state.
//!
//! Keeps [`ThreeWayMergeState`] alive per conflicted path across frames so individual conflict
//! resolutions (`Accept Ours / Theirs / Both`, `Undo`) survive re-emission until the user clicks
//! `Apply & Mark Resolved` (which writes the assembled text atomically and runs `git add`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kode_git::{
    DiffCompareMode, DiffRow, DiffViewRow, GitCommandIsolation, GitOpKind, LineSelectionMode,
    MergeChunk, MergeConflictAction, StageLine, ThreeWayMergeState, apply_line_selection,
};

use super::GitLogController;
use crate::workbench_app::controller::git_log::diff::max_diff_scroll_row;
use crate::workbench_app::emit::diff::unified::visual_row_count_wrapped;

/// Persisted 3-way merge resolution session for one conflicted repository-relative path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MergeSessionState {
    /// Underlying chunk model holding resolved/unresolved choices across frames.
    pub(crate) merge: ThreeWayMergeState,
    /// Currently focused conflict index (`0..total_conflicts`) for Prev/Next navigation.
    pub(crate) active_conflict_index: usize,
    /// Fingerprint tuple preventing accidental reset when extras arrive unchanged.
    stages_key: (String, String, String, bool),
}

impl MergeSessionState {
    /// Creates a new session from Stage `1/2/3` texts.
    #[must_use]
    pub(crate) fn new(
        path: &str,
        base: &str,
        current: &str,
        incoming: &str,
        no_common_ancestor: bool,
    ) -> Self {
        Self {
            merge: ThreeWayMergeState::from_texts(
                path.into(),
                base,
                current,
                incoming,
                no_common_ancestor,
            ),
            active_conflict_index: 0,
            stages_key: (
                base.to_owned(),
                current.to_owned(),
                incoming.to_owned(),
                no_common_ancestor,
            ),
        }
    }

    /// Returns ordered conflict chunk IDs present in this merge session.
    #[must_use]
    pub(crate) fn conflict_ids(&self) -> Vec<usize> {
        self.merge
            .chunks
            .iter()
            .filter_map(|chunk| match chunk {
                MergeChunk::Conflict(state) => Some(state.id),
                _ => None,
            })
            .collect()
    }

    /// Returns the currently focused conflict ID, if any conflicts remain in the model.
    #[must_use]
    pub(crate) fn active_conflict_id(&self) -> Option<usize> {
        let ids = self.conflict_ids();
        ids.get(self.active_conflict_index)
            .or_else(|| ids.first())
            .copied()
    }

    /// Moves focus between conflict chunks (`Prev` / `Next Conflict`), wrapping cleanly.
    pub(crate) fn step_conflict(&mut self, delta: isize) {
        let count = self.conflict_ids().len();
        if count == 0 {
            self.active_conflict_index = 0;
            return;
        }
        self.active_conflict_index =
            (self.active_conflict_index as isize + delta).rem_euclid(count as isize) as usize;
    }

    /// Resolves `conflict_id` using `action`.
    pub(crate) fn resolve(&mut self, conflict_id: usize, action: MergeConflictAction) -> bool {
        self.merge.resolve_conflict(conflict_id, action)
    }

    /// Reverts `conflict_id` back to unresolved.
    pub(crate) fn undo(&mut self, conflict_id: usize) -> bool {
        self.merge.undo_resolution(conflict_id)
    }

    /// Checks whether Stage `1/2/3` texts match this cached session.
    #[must_use]
    pub(crate) fn matches_stages(
        &self,
        base: &str,
        current: &str,
        incoming: &str,
        no_common_ancestor: bool,
    ) -> bool {
        self.stages_key.0 == base
            && self.stages_key.1 == current
            && self.stages_key.2 == incoming
            && self.stages_key.3 == no_common_ancestor
    }
}

/// Persisted line-level selection inside the active Diff viewer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffLineSelectionState {
    pub(crate) selected: BTreeSet<StageLine>,
    pub(crate) anchor: Option<StageLine>,
    /// Tracks whether the latest click originated with Shift held for range selection.
    pub(crate) shift_held: bool,
}

impl DiffLineSelectionState {
    /// Clears all selected lines and resets the Shift+Click anchor.
    pub(crate) fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// Toggles one line or selects a contiguous range when `shift` is `true`.
    pub(crate) fn toggle(
        &mut self,
        target: StageLine,
        shift: bool,
        ordered: &[StageLine],
    ) {
        if shift
            && let Some(anchor) = self.anchor
            && let (Some(a), Some(b)) = (
                ordered.iter().position(|item| *item == anchor),
                ordered.iter().position(|item| *item == target),
            )
        {
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            for line in &ordered[start..=end] {
                self.selected.insert(*line);
            }
            return;
        }
        if !self.selected.remove(&target) {
            self.selected.insert(target);
        }
        self.anchor = Some(target);
    }
}

/// Combined DD-14 state embedded inside `WpE4State` to keep `GitLogController` compact.
#[derive(Clone, Debug, Default)]
pub(crate) struct GitDd14State {
    pub(crate) merge_sessions: BTreeMap<String, MergeSessionState>,
    pub(crate) line_selection: DiffLineSelectionState,
}

/// Collects selectable `StageLine` entries in visual diff order for Shift+Click ranges.
#[must_use]
pub(crate) fn ordered_selectable_lines_from_rows(rows: &[DiffViewRow]) -> Vec<StageLine> {
    let mut out = Vec::new();
    for view_row in rows {
        if let DiffViewRow::Content { row, .. } = view_row {
            match row {
                DiffRow::Removed(line) => {
                    out.push(StageLine::Old(line.line_number().saturating_sub(1) as usize));
                }
                DiffRow::Added(line) => {
                    out.push(StageLine::New(line.line_number().saturating_sub(1) as usize));
                }
                DiffRow::Modified { old, new, .. } => {
                    out.push(StageLine::Old(old.line_number().saturating_sub(1) as usize));
                    out.push(StageLine::New(new.line_number().saturating_sub(1) as usize));
                }
                DiffRow::Equal(_) | DiffRow::Gap => {}
            }
        }
    }
    out
}

impl GitLogController {
    /// Ensures a persistent [`MergeSessionState`] exists for the active conflict diff path.
    pub(crate) fn sync_active_merge_session(&mut self) {
        let Some(doc) = self.diff_doc.as_ref() else {
            return;
        };
        let (left, right) = doc.mode().side_badges();
        if left != "CONFLICT" && right != "CONFLICT" {
            return;
        }
        let path = doc.path().to_owned();
        let extras = self.cached_diff_extras(&path, true);
        let no_base = extras.conflict_base_text.is_none();
        let base = extras.conflict_base_text.as_deref().unwrap_or("");
        let current = extras.conflict_current_text.as_deref().unwrap_or("");
        let incoming = extras.conflict_incoming_text.as_deref().unwrap_or("");
        let needs_rebuild = match self.e4.dd14.merge_sessions.get(&path) {
            Some(existing) => !existing.matches_stages(base, current, incoming, no_base),
            None => true,
        };
        if needs_rebuild {
            self.e4.dd14.merge_sessions.insert(
                path.clone(),
                MergeSessionState::new(&path, base, current, incoming, no_base),
            );
        }
    }

    /// Returns the persisted merge session for the currently open conflict diff, if present.
    #[cfg(test)]
    pub(crate) fn active_merge_session(&self) -> Option<&MergeSessionState> {
        let path = self.diff_doc.as_ref()?.path();
        self.e4.dd14.merge_sessions.get(path)
    }

    /// Returns a mutable persisted merge session for the currently open conflict diff.
    pub(crate) fn active_merge_session_mut(&mut self) -> Option<&mut MergeSessionState> {
        let path = self.diff_doc.as_ref()?.path().to_owned();
        self.e4.dd14.merge_sessions.get_mut(&path)
    }

    /// Moves focus between conflict chunks (`Prev` / `Next Conflict`).
    pub(crate) fn step_merge_conflict(&mut self, delta: isize) {
        self.sync_active_merge_session();
        if let Some(session) = self.active_merge_session_mut() {
            session.step_conflict(delta);
        }
    }

    /// Resolves a specific conflict chunk by ID inside the persisted session.
    pub(crate) fn resolve_merge_conflict_by_id(
        &mut self,
        conflict_id: usize,
        action: MergeConflictAction,
    ) -> bool {
        self.sync_active_merge_session();
        self.active_merge_session_mut()
            .is_some_and(|session| session.resolve(conflict_id, action))
    }

    /// Undoes a resolved conflict chunk back to unresolved.
    pub(crate) fn undo_merge_conflict_by_id(&mut self, conflict_id: usize) -> bool {
        self.sync_active_merge_session();
        self.active_merge_session_mut()
            .is_some_and(|session| session.undo(conflict_id))
    }

    /// Resolves all unresolved conflict chunks in the active session using `action`.
    pub(crate) fn resolve_all_merge_conflicts(&mut self, action: MergeConflictAction) {
        self.sync_active_merge_session();
        if let Some(session) = self.active_merge_session_mut() {
            match action {
                MergeConflictAction::AcceptCurrent => session.merge.accept_all_current(),
                MergeConflictAction::AcceptIncoming => session.merge.accept_all_incoming(),
                other => {
                    for id in session.conflict_ids() {
                        let _ = session.resolve(id, other);
                    }
                }
            }
        }
    }

    /// Writes the assembled 3-way merge output atomically and marks the path resolved via `git add`.
    pub(crate) fn apply_and_mark_merge_resolved(&mut self) -> Result<String, String> {
        self.sync_active_merge_session();
        let path = self
            .diff_doc
            .as_ref()
            .map(|doc| doc.path().to_owned())
            .ok_or_else(|| "no active conflict merge view".to_owned())?;
        let (assembled, unresolved) = {
            let session = self
                .e4
                .dd14
                .merge_sessions
                .get(&path)
                .ok_or_else(|| "merge session not initialized".to_owned())?;
            (session.merge.assemble_result(), session.merge.unresolved_count())
        };
        if unresolved > 0 {
            return Err(format!("{unresolved} conflict(s) still unresolved"));
        }
        self.ensure_repo()?;
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        write_file_atomic(repo.worktree_dir(), &path, assembled.as_bytes())?;
        let out = GitCommandIsolation::build_command(
            GitOpKind::WorktreeMutating,
            repo,
            false,
            ["add", "--", &path],
        )
        .map_err(|e| e.to_string())?
        .output()
        .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(kode_git::redact_sensitive_text(
                String::from_utf8_lossy(&out.stderr).trim(),
            ));
        }
        self.e4.dd14.merge_sessions.remove(&path);
        self.close_diff();
        let _ = self.refresh();
        Ok(path)
    }

    /// Toggles selection of one selectable diff line (supporting Shift+Click ranges).
    pub(crate) fn toggle_diff_line(&mut self, target: StageLine, shift: bool) {
        let Some(doc) = self.diff_doc.as_ref() else {
            return;
        };
        let ordered = ordered_selectable_lines_from_rows(&doc.visible_rows());
        self.e4.dd14.line_selection.toggle(target, shift, &ordered);
    }

    /// Clears selected diff lines (called on path/mode switch or mutation success).
    pub(crate) fn clear_diff_line_selection(&mut self) {
        self.e4.dd14.line_selection.clear();
    }

    /// Returns the number of currently selected diff lines.
    #[cfg(test)]
    pub(crate) fn selected_diff_line_count(&self) -> usize {
        self.e4.dd14.line_selection.selected.len()
    }

    /// Stages only the currently selected diff lines via three-text synthesis.
    pub(crate) fn stage_selected_diff_lines(&mut self) -> Result<usize, String> {
        self.apply_selected_diff_lines(true)
    }

    /// Unstages only the currently selected diff lines via three-text synthesis.
    pub(crate) fn unstage_selected_diff_lines(&mut self) -> Result<usize, String> {
        self.apply_selected_diff_lines(false)
    }

    /// Reverts only the currently selected working-tree lines back toward `index`.
    pub(crate) fn revert_selected_diff_lines(&mut self) -> Result<usize, String> {
        let selected = self.e4.dd14.line_selection.selected.clone();
        if selected.is_empty() {
            return Err("no diff lines selected".to_owned());
        }
        let (path, mode) = self
            .active_diff_target()
            .ok_or_else(|| "no active diff view".to_owned())?;
        // Revert compares against the index, so line indices must originate from `IndexVsWorktree`
        // (matching `DiffCompareMode::allows_revert_hunk` and avoiding coordinate mismatch when `head != index`).
        if !matches!(mode, DiffCompareMode::IndexVsWorktree) {
            return Err("reverting selected lines is only available in Index vs Worktree diffs".to_owned());
        }
        self.ensure_repo()?;
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        let fp = repo.index_fingerprint().map_err(|e| e.to_string())?;
        let count = selected.len();
        apply_line_selection(
            repo,
            &path,
            Some(&fp),
            &selected,
            LineSelectionMode::RevertInWorktree,
        )
        .map_err(|e| e.to_string())?;
        self.e4.dd14.line_selection.clear();
        self.reopen_after_line_mutation(&path, mode)?;
        Ok(count)
    }

    fn apply_selected_diff_lines(&mut self, stage: bool) -> Result<usize, String> {
        let selected = self.e4.dd14.line_selection.selected.clone();
        if selected.is_empty() {
            return Err("no diff lines selected".to_owned());
        }
        let (path, mode) = self
            .active_diff_target()
            .ok_or_else(|| "no active diff view".to_owned())?;
        let synth_mode = match (stage, &mode) {
            (true, DiffCompareMode::IndexVsWorktree) => {
                LineSelectionMode::StageFromIndexVsWorktree
            }
            (true, DiffCompareMode::HeadVsWorktree) => LineSelectionMode::StageFromHeadVsWorktree,
            (false, DiffCompareMode::HeadVsIndex) => LineSelectionMode::UnstageFromHeadVsIndex,
            (false, DiffCompareMode::HeadVsWorktree) => {
                LineSelectionMode::UnstageFromHeadVsWorktree
            }
            _ => return Err("line staging is not supported in this diff mode".to_owned()),
        };
        self.ensure_repo()?;
        let repo = self
            .repo
            .as_ref()
            .ok_or_else(|| crate::workbench_app::i18n::tr("git-repo-unavailable"))?;
        let fp = repo.index_fingerprint().map_err(|e| e.to_string())?;
        let count = selected.len();
        apply_line_selection(repo, &path, Some(&fp), &selected, synth_mode)
            .map_err(|e| e.to_string())?;
        self.e4.dd14.line_selection.clear();
        self.reopen_after_line_mutation(&path, mode)?;
        Ok(count)
    }

    fn reopen_after_line_mutation(
        &mut self,
        path: &str,
        mode: DiffCompareMode,
    ) -> Result<(), String> {
        let prev_scroll = self.diff_scroll_row;
        self.open_diff_path(path, mode)?;
        if let Some(doc) = &self.diff_doc {
            let total = visual_row_count_wrapped(
                &doc.visible_rows(),
                self.diff_layout,
                self.diff_viewport.word_wrap,
            );
            let max_row = max_diff_scroll_row(total, self.diff_visible_rows);
            self.diff_scroll_row = prev_scroll.min(max_row);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn seed_diff_extras_for_test(
        &mut self,
        path: &str,
        is_conflict: bool,
        extras: crate::workbench_app::git::exec_worker::DiffExtraPayloads,
    ) {
        self.async_git.diff_extras_cache = Some((
            super::async_git::DiffExtrasKey {
                path: path.to_owned(),
                is_conflict,
                snapshot_seq: self.diff_snapshot_seq,
            },
            extras,
        ));
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod state_tests;

fn write_file_atomic(root: &Path, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
    let normalized = rel_path.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.split('/').any(|s| s == "..") {
        return Err("invalid repository-relative merge path".to_owned());
    }
    let target = root.join(trimmed);
    let tmp = target.with_file_name(format!(
        ".kode-merge-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}
